//! Original WOFF2 assets are part of the portable executable. Map and unpack
//! them only on demand. No font is installed or read from a document folder.
use std::{ptr::null_mut, sync::OnceLock};
use windows::Win32::Graphics::{DirectWrite::*, Gdi::*};
use windows::core::HSTRING;

struct Face {
    files: &'static [&'static [u8]],
    names: &'static [&'static str],
    license: &'static [u8],
    loaded: OnceLock<Option<&'static str>>,
}
macro_rules! asset {
    ("misans-sc.woff2") => {
        optional_misans!("misans-sc.woff2")
    };
    ("misans-latin.woff2") => {
        optional_misans!("misans-latin.woff2")
    };
    ($name:literal) => {
        include_bytes!(concat!("../../../public/fonts/", $name))
    };
}
macro_rules! optional_misans {
    ($name:literal) => {{
        #[cfg(justmd_misans)]
        {
            include_bytes!(concat!("../../../public/fonts/", $name))
        }
        #[cfg(not(justmd_misans))]
        {
            &[]
        }
    }};
}
macro_rules! face {
    ($file:tt, $license:literal, $names:expr $(,$bold:literal)?) => {
        Face{files:&[asset!($file) $(,asset!($bold))?], names:$names,license:asset!($license),loaded:OnceLock::new()}
    };
}
static FACES: [Face; 11] = [
    face!(
        "noto-sans-sc.woff2",
        "noto-sans-sc-OFL.txt",
        &["Noto Sans SC"]
    ),
    face!(
        "lxgw-wenkai-lite.woff2",
        "lxgw-wenkai-lite-OFL.txt",
        &["LXGW WenKai Lite", "霞鹜文楷 Lite"]
    ),
    face!(
        "zcool-xiaowei.woff2",
        "zcool-xiaowei-OFL.txt",
        &["ZCOOL XiaoWei", "站酷小薇体 常规", "站酷小薇体"]
    ),
    face!("misans-sc.woff2", "misans-license.pdf", &["MiSans"]),
    face!(
        "cascadia-mono.woff2",
        "cascadia-mono-OFL.txt",
        &["Cascadia Mono"]
    ),
    face!("noto-sans.woff2", "noto-sans-OFL.txt", &["Noto Sans"]),
    face!(
        "inter.woff2",
        "inter-OFL.txt",
        &[
            "Inter Variable Text",
            "Inter Variable",
            "Inter",
            "InterVariable"
        ]
    ),
    face!(
        "lora-regular.woff2",
        "lora-OFL.txt",
        &["Lora"],
        "lora-bold.woff2"
    ),
    face!(
        "misans-latin.woff2",
        "misans-license.pdf",
        &["MiSans Latin"]
    ),
    face!(
        "jetbrains-mono-regular.woff2",
        "jetbrains-mono-OFL.txt",
        &["JetBrains Mono"],
        "jetbrains-mono-bold.woff2"
    ),
    face!(
        "ibm-plex-mono-regular.woff2",
        "ibm-plex-mono-OFL.txt",
        &["IBM Plex Mono"],
        "ibm-plex-mono-bold.woff2"
    ),
];
fn face(row: usize, index: usize) -> Option<&'static Face> {
    let id = match (row, index) {
        (0, 6..=9) => index - 6,
        (1, 5) => 4,
        (1, 7) => 5,
        (1, 8) => 1,
        (1, 9..=13) => index - 3,
        _ => return None,
    };
    Some(&FACES[id])
}
fn resources(face: &Face) -> bool {
    !face.license.is_empty() && face.files.iter().all(|bytes| !bytes.is_empty())
}

fn register(factory: &IDWriteFactory5, bytes: &[u8]) -> Option<()> {
    if !(48..=16 * 1024 * 1024).contains(&bytes.len())
        || !bytes.starts_with(b"wOF2")
        || u32::from_be_bytes(bytes[16..20].try_into().ok()?) > 64 * 1024 * 1024
    {
        return None;
    }
    unsafe {
        let stream = factory
            .UnpackFontFile(
                DWRITE_CONTAINER_TYPE_WOFF2,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
            )
            .ok()?;
        let n = stream.GetFileSize().ok()?;
        if !(1..=64 * 1024 * 1024).contains(&n) {
            return None;
        }
        let mut data = null_mut();
        let mut context = null_mut();
        stream
            .ReadFileFragment(&mut data, 0, n, &mut context)
            .ok()?;
        let mut count = 0u32;
        // GDI copies the bytes. The registration is private to this process
        // and retained once for its lifetime, including other open windows.
        let font = AddFontMemResourceEx(data, n as u32, None, &raw mut count);
        stream.ReleaseFileFragment(context);
        (!font.is_invalid() && count > 0).then_some(())
    }
}
fn selected(face: &str) -> Option<String> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let font = CreateFontW(
            -15,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            &HSTRING::from(face),
        );
        if font.is_invalid() {
            let _ = DeleteDC(dc);
            return None;
        }
        let prev = SelectObject(dc, font.into());
        let mut name = [0u16; 64];
        GetTextFaceW(dc, Some(&mut name));
        SelectObject(dc, prev);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        Some(String::from_utf16_lossy(
            &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
        ))
    }
}
fn load(face: &Face) -> Option<&'static str> {
    if !resources(face) {
        return None;
    }
    let factory: IDWriteFactory5 =
        unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
    register(&factory, face.files[0])?;
    for bold in &face.files[1..] {
        let _ = register(&factory, bold);
    }
    face.names
        .iter()
        .copied()
        .find(|name| selected(name).is_some_and(|actual| face.names.contains(&actual.as_str())))
}

pub(super) fn available(row: usize, index: usize) -> bool {
    face(row, index).is_some_and(|f| f.loaded.get().map_or_else(|| resources(f), Option::is_some))
}
pub(super) fn family(row: usize, index: usize) -> Option<&'static str> {
    let f = face(row, index)?;
    *f.loaded.get_or_init(|| load(f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn private_faces_load_from_the_application_resources() {
        if unsafe { DWriteCreateFactory::<IDWriteFactory5>(DWRITE_FACTORY_TYPE_SHARED) }.is_err() {
            return;
        }
        for f in &FACES {
            if !resources(f) {
                assert!(!cfg!(justmd_misans) && f.names[0].starts_with("MiSans"));
                continue;
            }
            let name = f.loaded.get_or_init(|| load(f));
            println!("Private face {} -> {name:?}", f.names[0]);
            let name = name.unwrap_or_else(|| panic!("GDI substituted {}", f.names[0]));
            assert!(selected(name).is_some_and(|actual| f.names.contains(&actual.as_str())));
        }
    }

    #[test]
    #[ignore = "isolated RichEdit selection check with a temporary bilingual document"]
    fn private_fonts_reach_the_rich_edit_runs() {
        use crate::{preferences::Preferences, text::View};
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::{Controls::RichEdit::*, WindowsAndMessaging::SendMessageW},
        };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fonts.md");
        fs::write(&path, "中文 JetBrains").unwrap();
        let doc = justmd_native::ReadingDocument::open(&path).unwrap();
        crate::host::with_window(|window, _| {
            let default = Preferences::default();
            let mut changing = View::prepare(window, &doc, true, default)?;
            changing.set_instant(true)?;
            let language =
                || unsafe { SendMessageW(changing.handle(), EM_GETLANGOPTIONS, None, None).0 };
            let initial = language();
            let mut alternate = default;
            assert!(alternate.body.select(0, 8));
            changing.restyle_source(window, alternate)?;
            assert_eq!(
                unsafe { SendMessageW(changing.handle(), EM_GETLANGOPTIONS, None, None).0 }
                    & IMF_AUTOFONT as isize,
                0
            );
            changing.restyle_source(window, default)?;
            assert_eq!(
                unsafe { SendMessageW(changing.handle(), EM_GETLANGOPTIONS, None, None).0 },
                initial
            );
            assert_eq!(changing.content()?, "中文 JetBrains");
            drop(changing);
            let mut mismatched = Vec::new();
            for (row, index) in (6..=9)
                .map(|n| (0, n))
                .chain([5, 7, 9, 10, 11, 12, 13].map(|n| (1, n)))
            {
                let f = face(row, index).unwrap();
                if !resources(f) {
                    continue;
                }
                let mut prefs = Preferences::default();
                assert!(prefs.body.select(row, index));
                let typography = prefs.typography();
                let (range, expected) = if row == 0 {
                    (0..2, typography.cjk)
                } else {
                    (3..12, typography.latin)
                };
                assert!(
                    f.names.contains(&expected),
                    "expected {}, got {expected}",
                    f.names[0]
                );
                for instant in [false, true] {
                    let mut view = View::prepare(window, &doc, instant, prefs)?;
                    if instant {
                        view.set_instant(true)?;
                    }
                    view.select_match(range.clone());
                    let mut fmt = CHARFORMATW {
                        cbSize: size_of::<CHARFORMATW>() as u32,
                        ..Default::default()
                    };
                    unsafe {
                        SendMessageW(
                            view.handle(),
                            EM_GETCHARFORMAT,
                            Some(WPARAM(SCF_SELECTION as usize)),
                            Some(LPARAM((&raw mut fmt) as isize)),
                        );
                    }
                    let end = fmt
                        .szFaceName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(fmt.szFaceName.len());
                    let actual = String::from_utf16_lossy(&fmt.szFaceName[..end]);
                    println!("RichEdit instant={instant} {} -> {actual}", f.names[0]);
                    if !f.names.contains(&actual.as_str()) {
                        mismatched.push((instant, expected, actual));
                    }
                }
            }
            assert!(mismatched.is_empty(), "{mismatched:?}");
            Ok(())
        })
        .unwrap();
    }
}
