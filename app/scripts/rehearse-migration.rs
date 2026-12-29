//! Isolated rehearsal only. Run through rehearse-migration.mjs.
use justmd_core::{mobile::MobileDocument, storage::supports_markdown_path};
use justmd_native::{ReadingDocument, Recovery, appearance::Theme};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

#[allow(dead_code)]
#[path = "../src-tauri/src/android_attachment.rs"]
mod android_attachment;

// Exercise the Android store itself, including its unsupported-entry policy.
mod android_memory {
    include!("../src-tauri/src/android_reading_memory.rs");

    pub(super) fn check(path: PathBuf, expected: &serde_json::Value, update: bool) {
        let memory = ReadingMemory::load(path.clone());
        let visible = memory.positions().unwrap();
        assert_eq!(serde_json::to_value(&visible).unwrap(), *expected);
        if update {
            let (key, mut pos) = visible.into_iter().next().unwrap();
            pos.ratio = 0.91;
            memory.store(key.clone(), pos).unwrap();
            let reopened = ReadingMemory::load(path).positions().unwrap();
            assert_eq!(reopened.last().unwrap().0, key);
            assert_eq!(reopened.last().unwrap().1.ratio, 0.91);
        }
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Manifest = BTreeMap<PathBuf, blake3::Hash>;
const DRAFTS: &str = "cache/markdown-drafts";
const ANDROID: &str = "android/reading-positions.json";
const PREFERENCES: &str = "desktop/localStorage.json";
const RECENT: &str = "desktop/recent-documents.json";
const WINDOW: &str = "desktop/window.json";
const BOUND: &str = "documents/甲/记录🌊.md";
const OTHER: &str = "documents/乙/记录🌊.md";
const UNSAVED: &str = "# 待保存\r\n原内容被改动 🌙\n";

fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn manifest(root: &Path) -> Result<Manifest> {
    fn walk(root: &Path, dir: &Path, files: &mut Manifest) -> Result<()> {
        for item in fs::read_dir(dir)? {
            let entry = item?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(root, &path, files)?;
            } else {
                assert!(kind.is_file(), "fixture must not contain links");
                files.insert(
                    path.strip_prefix(root)?.to_owned(),
                    blake3::hash(&fs::read(path)?),
                );
            }
        }
        Ok(())
    }
    let mut files = Manifest::new();
    walk(root, root, &mut files)?;
    Ok(files)
}

fn copy_checked(from: &Path, to: &Path) -> Result<()> {
    let files = manifest(from)?;
    for file in files.keys() {
        let target = to.join(file);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::copy(from.join(file), target)?;
    }
    assert_eq!(manifest(to)?, files);
    Ok(())
}

fn seed(legacy: &Path, preview: &Path) -> Result<()> {
    for sub in ["desktop", "android", DRAFTS, "documents/甲", "documents/乙"] {
        fs::create_dir_all(legacy.join(sub))?;
    }
    let file = legacy.join(BOUND);
    let other = legacy.join(OTHER);
    let draft = legacy.join(DRAFTS).join("draft-3vFp3R.md");
    fs::write(&file, "\u{feff}# 一\r\n\r\n两个目录\r\n\r\n同名文件\r\n")?;
    fs::write(&other, "# 二\n\n内容不同\n")?;
    fs::write(&draft, "\u{feff}# 新草稿\r\n中文 🌊\n\r结尾无换行")?;
    fs::write(
        legacy.join(DRAFTS).join("draft-Tv7elQ.md"),
        "未进最近列表\n",
    )?;
    let html = legacy.join("documents/旧.html");
    fs::write(&html, "<h1>旧版原文</h1>")?;
    fs::write(
        legacy.join(RECENT),
        serde_json::to_vec(&json!([
            {"path": file, "key": file.canonicalize()?, "draft": false},
            {"path": draft, "key": draft.canonicalize()?, "draft": true},
            {"path": html, "key": html.canonicalize()?},
            {"path": other, "key": other.canonicalize()?}
        ]))?,
    )?;
    fs::write(
        legacy.join(WINDOW),
        json!({
            "left": -1220, "top": 20, "right": -80, "bottom": 780, "maximized": true
        })
        .to_string(),
    )?;
    fs::write(legacy.join(PREFERENCES), json!({
        "justmd.readingView": "instant", "justmd.readingEditor": "source",
        (format!("justmd.readingView:{}", file.display())): "preview",
        "justmd.interactiveTables": "true", "justmd.documentOpenMode": "tabs",
        "justmd.autoSave": "yes", "justmd.autoSaveMode": "3m",
        "justmd.colorMode": "dark", "justmd.lastDarkPalette": "twilight",
        "justmd.readingWidth": "960", "justmd.dock": "bottom",
        "justmd.sidebarWidth": "260", "justmd.outline": "outline", "justmd.showStatus": "false",
        "justmd.readingStyles": json!({"body-size": 17, "body-line": 1.68, "body-alpha": 92}).to_string(),
        "justmd.future": "保持原值"
    }).to_string())?;
    let position = |path: &Path, ratio: f64| -> Result<Value> {
        let name = path.file_name().unwrap().to_str().unwrap();
        let doc = MobileDocument::open(name, fs::read(path)?, supports_markdown_path(path))?;
        Ok(json!([format!("{name}:{}", doc.id()), {"block": 0, "fraction": 0.125, "ratio": ratio}]))
    };
    let text = legacy.join("documents/文本.TXT");
    fs::write(&text, "纯文本\n")?;
    fs::write(legacy.join(ANDROID), json!([
        [format!("旧.html:{}", blake3::hash(&fs::read(html)?)), {"block": 2,"fraction": 0.1,"ratio": 0.3,"htmlMode": "mobile"}],
        position(&file, 0.65)?, position(&other, 0.2)?, position(&text, 1.0)?
    ]).to_string())?;

    // A previous native session must survive either cutover or rollback.
    fs::create_dir_all(preview.join("values"))?;
    fs::write(preview.join("values/Width"), 600u32.to_le_bytes())?;
    let bound = ReadingDocument::open(&file)?;
    Recovery::claim(&preview.join("recovery"), None)?.put(
        Some(&file),
        &bound.source(),
        UNSAVED,
        bound.bom(),
        bound.revision,
    )?;
    Ok(())
}

// Serialize only the exercised NativePreview registry values to individual
// temporary files. Storing the export separately protects all other keys.
fn settings(source: &Path, target: &Path) -> Result<()> {
    let prefs = read_json(&source.join(PREFERENCES))?;
    let value = |key: &str| prefs[format!("justmd.{key}")].as_str().unwrap_or("");
    let styles: Value = serde_json::from_str(value("readingStyles"))?;
    let mode = if value("autoSave") == "yes" {
        match value("autoSaveMode") {
            "change" => 1,
            "3m" => 2,
            "5m" => 3,
            _ => 0,
        }
    } else {
        0
    };
    let palette = match (value("colorMode"), value("lastDarkPalette")) {
        ("dark", "charcoal") => Theme::Dark,
        ("dark", "twilight") => Theme::MistDark,
        ("dark", "espresso") => Theme::SoftDark,
        _ => Theme::System,
    };
    for (name, data) in [
        ("AutosaveMode", mode),
        ("MultiTab", u32::from(value("documentOpenMode") == "tabs")),
        (
            "InteractiveTables",
            u32::from(value("interactiveTables") == "true"),
        ),
        ("HideStatus", u32::from(value("showStatus") == "false")),
        (
            "EditingToolbar",
            match value("dock") {
                "hidden" => 0,
                "top" => 1,
                _ => 2,
            },
        ),
        (
            "HeadingRail",
            match value("outline") {
                "hidden" => 0,
                "outline" => 2,
                _ => 1,
            },
        ),
        (
            "TreeWidth",
            value("sidebarWidth").parse::<u32>()?.clamp(180, 460),
        ),
        (
            "Width",
            match value("readingWidth") {
                "600" => 600,
                "960" => 960,
                "full" => 0,
                _ => 760,
            },
        ),
        ("Palette", palette as u32),
        (
            "FontSize",
            styles["body-size"]
                .as_u64()
                .ok_or("missing size")?
                .clamp(12, 32) as u32,
        ),
    ] {
        fs::write(target.join(name), data.to_le_bytes())?;
    }
    let rect = read_json(&source.join(WINDOW))?;
    let mut binary = Vec::new();
    for name in ["left", "top", "right", "bottom"] {
        binary.extend_from_slice(
            &i32::try_from(rect[name].as_i64().ok_or("bad bounds")?)?.to_le_bytes(),
        );
    }
    binary.extend_from_slice(
        &i32::from(rect["maximized"].as_bool().ok_or("bad state")?).to_le_bytes(),
    );
    fs::write(target.join("WindowPlacementV1"), binary)?;
    let rows = read_json(&source.join(RECENT))?;
    let mut seen = Vec::new();
    let mut paths = Vec::new();
    for row in rows.as_array().ok_or("bad recent list")? {
        let path = Path::new(row["path"].as_str().ok_or("bad path")?);
        let key = row["key"].as_str().ok_or("bad key")?;
        if row["draft"] == true
            || !path.is_absolute()
            || !supports_markdown_path(path)
            || seen.contains(&key)
        {
            continue;
        }
        paths.extend(path.to_str().unwrap().encode_utf16().chain([0]));
        seen.push(key);
        if seen.len() == 5 {
            break;
        }
    }
    paths.push(0);
    fs::write(
        target.join("RecentMarkdown"),
        paths
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )?;
    Ok(())
}

fn drafts(source: &Path) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(source.join(DRAFTS))? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.file_name().to_string_lossy().starts_with("draft-")
            && supports_markdown_path(&entry.path())
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn stage(legacy: &Path, old: &Path, candidate: &Path) -> Result<()> {
    assert!(!candidate.exists());
    let store = candidate.join("recovery");
    Recovery::list(&store)?; // Create a private records-v1 using the application's policy.
    copy_checked(old, candidate)?;
    let source = candidate.join("archive");
    copy_checked(legacy, &source)?;
    settings(&source, &candidate.join("values"))?;
    fs::create_dir(candidate.join("android"))?;
    fs::copy(source.join(ANDROID), candidate.join(ANDROID))?;
    for path in drafts(&source)? {
        let doc = ReadingDocument::open(&path)?;
        Recovery::claim(&store, None)?.put(None, "", &doc.source(), doc.bom(), 0)?;
    }
    Ok(())
}

fn verify(legacy: &Path, dir: &Path) -> Result<()> {
    assert_eq!(manifest(legacy)?, manifest(&dir.join("archive"))?);
    let values = dir.join("values");
    for (name, expected) in [
        ("AutosaveMode", 2u32),
        ("MultiTab", 1),
        ("InteractiveTables", 1),
        ("HideStatus", 1),
        ("EditingToolbar", 2),
        ("HeadingRail", 2),
        ("TreeWidth", 260),
        ("Width", 960),
        ("Palette", 9),
        ("FontSize", 17),
    ] {
        assert_eq!(
            fs::read(values.join(name))?,
            expected.to_le_bytes(),
            "{name}"
        );
    }
    assert_eq!(
        fs::read(values.join("WindowPlacementV1"))?,
        [-1220i32, 20, -80, 780, 1]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect::<Vec<_>>()
    );
    let recent = fs::read(values.join("RecentMarkdown"))?;
    assert_eq!(recent.len() % 2, 0);
    let wide = recent
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect::<Vec<_>>();
    assert_eq!(
        String::from_utf16(&wide)?,
        format!(
            "{}\0{}\0\0",
            legacy.join(BOUND).display(),
            legacy.join(OTHER).display()
        )
    );

    let positions = read_json(&legacy.join(ANDROID))?;
    let active = &positions.as_array().unwrap()[1..];
    assert_ne!(active[0][0], active[1][0]);
    assert_eq!(
        fs::read(dir.join(ANDROID))?,
        fs::read(legacy.join(ANDROID))?
    );
    android_memory::check(dir.join(ANDROID), &json!(active), false);

    let store = dir.join("recovery");
    let entries = Recovery::list(&store)?;
    if entries.len() != 3 {
        return Err("incomplete recovery set".into());
    }
    let mut drafts_read = vec![];
    for entry in entries {
        let record = Recovery::claim(&store, Some(&entry.id))?.read()?;
        if let Some(path) = record.path {
            assert_eq!(path, legacy.join(BOUND));
            let file = ReadingDocument::open(&path)?;
            assert_eq!(record.revision, file.revision);
            assert_eq!(record.original, file.source());
            assert_eq!(record.bom, file.bom());
            assert_eq!(record.edited, UNSAVED);
        } else {
            assert!(record.original.is_empty() && record.revision == 0);
            let mut bytes = Vec::new();
            if record.bom {
                bytes.extend_from_slice(b"\xef\xbb\xbf");
            }
            bytes.extend(record.edited.as_bytes());
            drafts_read.push(bytes);
        }
    }
    let mut originals = drafts(legacy)?
        .iter()
        .map(fs::read)
        .collect::<std::io::Result<Vec<_>>>()?;
    originals.sort();
    drafts_read.sort();
    assert_eq!(drafts_read, originals);
    Ok(())
}

// A real process exit between the two renames. Never accept paths or profiles.
fn interrupt() -> Result<()> {
    let root = env::current_dir()?;
    assert_eq!(
        root.parent().unwrap().canonicalize()?,
        env::temp_dir().canonicalize()?
    );
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("justmd-rehearsal-data-")
    );
    assert_eq!(fs::read("marker")?, b"JustMD test fixture");
    fs::rename("preview", "backup")?;
    process::exit(86);
}

fn main() -> Result<()> {
    if env::args_os().nth(1).is_some() {
        assert_eq!(env::args_os().nth(1).unwrap(), "--interrupt-test");
        return interrupt();
    }
    let scratch = tempfile::Builder::new()
        .prefix("justmd-rehearsal-data-")
        .tempdir()?;
    let root = scratch.path();
    fs::write(root.join("marker"), b"JustMD test fixture")?;
    let legacy = root.join("legacy");
    let preview = root.join("preview");
    let stage_dir = root.join("staging");
    let backup = root.join("backup");
    seed(&legacy, &preview)?;
    let baseline = manifest(&legacy)?;
    let previous = manifest(&preview)?;
    let intact = || -> Result<()> {
        assert_eq!(baseline, manifest(&legacy)?);
        assert_eq!(previous, manifest(&preview)?);
        Ok(())
    };
    // A bad input must fail even when the first draft has already been converted.
    let damaged = root.join("damaged");
    copy_checked(&legacy, &damaged)?;
    fs::write(drafts(&damaged)?[1].as_path(), [0xff, 0x80, 0xff])?;
    let bad_bytes = manifest(&damaged)?;
    assert!(stage(&damaged, &preview, &stage_dir).is_err());
    assert_eq!(Recovery::list(&stage_dir.join("recovery"))?.len(), 2);
    assert_eq!(bad_bytes, manifest(&damaged)?);
    fs::rename(&stage_dir, root.join("failed"))?;
    intact()?;
    println!("PASS  invalid UTF-8 during conversion, prior profile unchanged");

    stage(&legacy, &preview, &stage_dir)?;
    verify(&legacy, &stage_dir)?;
    let record = manifest(&stage_dir)?
        .into_keys()
        .find(|p| p.extension().is_some_and(|e| e == "jmdr"))
        .unwrap();
    fs::write(stage_dir.join(record), b"JMDREC\0\x01")?;
    assert_eq!(
        verify(&legacy, &stage_dir).unwrap_err().to_string(),
        "incomplete recovery set"
    );
    fs::rename(&stage_dir, root.join("rejected"))?;
    intact()?;
    println!("PASS  truncated native recovery rejected before activation");

    stage(&legacy, &preview, &stage_dir)?;
    verify(&legacy, &stage_dir)?;
    let exit = Command::new(env::current_exe()?)
        .arg("--interrupt-test")
        .current_dir(root)
        .status()?;
    assert_eq!(exit.code(), Some(86));
    assert!(!preview.exists() && backup.is_dir() && stage_dir.is_dir());
    fs::rename(&backup, &preview)?;
    fs::rename(&stage_dir, root.join("interrupted"))?;
    intact()?;
    println!("PASS  process interruption after backup, previous profile restored");

    stage(&legacy, &preview, &stage_dir)?;
    verify(&legacy, &stage_dir)?;
    let checked = manifest(&stage_dir)?;
    fs::rename(&preview, &backup)?;
    fs::rename(&stage_dir, &preview)?;
    verify(&legacy, &preview)?;
    assert_eq!(checked, manifest(&preview)?);
    assert_eq!(previous, manifest(&backup)?);
    assert_eq!(baseline, manifest(&legacy)?);
    println!(
        "PASS  retry, 10 DWORDs, placement, recent paths, Android positions, 2 drafts and 1 checkpoint"
    );

    let original = read_json(&legacy.join(ANDROID))?;
    android_memory::check(
        preview.join(ANDROID),
        &json!(&original.as_array().unwrap()[1..]),
        true,
    );
    assert_eq!(read_json(&preview.join(ANDROID))?[0], original[0]);
    let updated = manifest(&preview)?;
    assert_ne!(updated, checked);
    let kept = root.join("retained");
    fs::rename(&preview, &kept)?;
    fs::rename(&backup, &preview)?;
    intact()?;
    assert_eq!(updated, manifest(&kept)?);
    println!(
        "PASS  rollback keeps new progress and restores all {} source + {} previous files byte-for-byte",
        baseline.len(),
        previous.len()
    );
    scratch.close()?;
    Ok(())
}
