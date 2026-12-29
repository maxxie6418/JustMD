use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    time::SystemTime,
};

use ropey::Rope;
use tempfile::{Builder, NamedTempFile};

use crate::storage::{LoadedMarkdown, decode_markdown};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskStamp {
    modified: Option<SystemTime>,
    contents: Option<blake3::Hash>,
}

fn short_revision(hash: blake3::Hash) -> u64 {
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&hash.as_bytes()[..8]);
    u64::from_le_bytes(bytes).max(1)
}

/// The native shells pass revisions across their UI and C boundaries as u64.
/// Include any UTF-8 BOM and the original line endings in this identifier.
pub fn content_revision(bytes: &[u8]) -> u64 {
    short_revision(blake3::hash(bytes))
}

const REVISION_BUFFER: usize = 64 * 1024;

/// The caller bounds the reader. Return None for malformed UTF-8 and keep
/// reading to the bound so a size violation or I/O failure takes priority.
/// Hash each byte once, including any BOM and the original line endings.
pub fn utf8_content_revision(mut reader: impl Read) -> io::Result<Option<u64>> {
    let mut bytes = vec![0; REVISION_BUFFER];
    let mut hash = blake3::Hasher::new();
    let mut pending = 0;
    let mut valid = true;
    loop {
        let count = match reader.read(&mut bytes[pending..]) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if !valid {
            continue;
        }
        let end = pending + count;
        hash.update(&bytes[pending..end]);
        match std::str::from_utf8(&bytes[..end]) {
            Ok(_) => pending = 0,
            Err(error) if error.error_len().is_none() => {
                // A short read may leave up to three bytes of a scalar.
                // Retain them only for validation, never for a second hash.
                pending = end - error.valid_up_to();
                bytes.copy_within(error.valid_up_to()..end, 0);
            }
            Err(_) => valid = false,
        }
    }
    Ok((valid && pending == 0).then(|| short_revision(hash.finalize())))
}

impl DiskStamp {
    pub fn revision(self) -> u64 {
        self.contents.map_or(0, short_revision)
    }

    pub fn matches_contents(self, other: Self) -> bool {
        self.contents == other.contents
    }

    fn missing() -> Self {
        Self {
            modified: None,
            contents: None,
        }
    }
}

pub struct DiskSnapshot {
    pub stamp: DiskStamp,
    bytes: Option<Vec<u8>>,
}

impl DiskSnapshot {
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::read_limited(path, u64::MAX)
    }

    fn read_limited(path: &Path, limit: u64) -> io::Result<Self> {
        for _ in 0..3 {
            let file = match File::open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(Self {
                        stamp: DiskStamp::missing(),
                        bytes: None,
                    });
                }
                Err(error) => return Err(error),
            };
            let before = file.metadata()?;
            if !before.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "目标不是普通文件",
                ));
            }
            let mut bytes = Vec::new();
            file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "源文件超过大小限制",
                ));
            }
            let after = fs::metadata(path);
            match after {
                Ok(after)
                    if after.len() == bytes.len() as u64
                        && after.modified().ok() == before.modified().ok()
                        && after.is_file() =>
                {
                    let stamp = DiskStamp {
                        modified: after.modified().ok(),
                        contents: Some(blake3::hash(&bytes)),
                    };
                    return Ok(Self {
                        stamp,
                        bytes: Some(bytes),
                    });
                }
                Ok(_) => (),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::Interrupted, "源文件仍在变化"))
    }

    pub fn markdown(&self) -> Result<LoadedMarkdown, String> {
        let bytes = self.bytes.as_ref().ok_or("源文件已不存在。")?;
        decode_markdown(bytes.clone())
    }

    pub fn exists(&self) -> bool {
        self.bytes.is_some()
    }
}

pub struct SaveBuffer {
    pub(crate) text: Rope,
    pub(crate) bom: bool,
    pub(crate) obsidian: bool,
}

impl SaveBuffer {
    /// Build a write-only snapshot without re-parsing the entire Markdown document.
    pub fn from_markdown(text: &str, bom: bool) -> Self {
        Self {
            text: Rope::from_str(text),
            bom,
            obsidian: false,
        }
    }

    pub fn render_html(&self, mut image: impl FnMut(&str) -> Option<String>) -> String {
        let index =
            crate::markdown::MarkdownIndex::with_obsidian(&self.text.to_string(), self.obsidian);
        index.render_entire(&self.text, false, &mut image)
    }
}

/// Identical standalone layout and content policy in the installed app and native preview.
pub fn export_html(title: &str, content: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:\"><title>{title}</title><style>\
      body{{font:16px/1.7 system-ui,sans-serif;max-width:52rem;margin:2rem auto;padding:0 1.2rem;color:#18181b}}\
      h1,h2,h3{{line-height:1.3}} a{{color:#2457aa}} img{{max-width:100%}}\
      table{{border-collapse:collapse;max-width:100%}}th,td{{border:1px solid #d4d4d8;padding:.3rem .6rem}}\
      pre{{white-space:pre-wrap;overflow-wrap:anywhere;padding:.65rem;background:#f4f4f5}} blockquote{{margin-left:0;border-left:3px solid #2457aa;padding-left:1rem}}\
      math{{font-family:'Cambria Math',math}}.document-math-block{{display:block;text-align:center;margin:.8em 0;padding-block:.25em;overflow-x:auto;overflow-y:hidden}}\
      .document-toc ol{{list-style:none;padding:0}}.document-toc li{{margin-inline-start:calc(var(--toc-indent,0)*.9em)}}\
      .document-footnotes{{margin-top:2em;border-top:1px solid #d4d4d8;padding-top:.75em}}\
      .document-footnotes li>p:last-of-type{{display:inline}}.document-alert-title{{font-weight:650}}\
      @media print{{body{{max-width:none;margin:0}}h1,h2,h3{{break-after:avoid}}tr{{break-inside:avoid}}}}\
      </style></head><body>{content}</body></html>"
    )
}

pub enum CheckedWrite {
    Written(DiskStamp),
    Changed(DiskSnapshot),
}

pub fn write_checked(
    path: &Path,
    expected: DiskStamp,
    buffer: &SaveBuffer,
) -> io::Result<CheckedWrite> {
    write_checked_if(path, buffer, u64::MAX, |stamp| {
        stamp.matches_contents(expected)
    })
}

/// The native reader can replace only an existing revision it has observed.
/// A missing file has revision zero and cannot be silently recreated.
pub fn write_checked_revision(
    path: &Path,
    expected: u64,
    buffer: &SaveBuffer,
    limit: u64,
) -> io::Result<CheckedWrite> {
    write_checked_if(path, buffer, limit, |stamp| {
        expected != 0 && stamp.revision() == expected
    })
}

fn write_checked_if(
    path: &Path,
    buffer: &SaveBuffer,
    limit: u64,
    accept: impl FnOnce(DiskStamp) -> bool,
) -> io::Result<CheckedWrite> {
    let (temp, hash) = stage(path, buffer)?;
    // Hash the latest source after staging so a slow write cannot use an old comparison.
    let latest = DiskSnapshot::read_limited(path, limit)?;
    if !accept(latest.stamp) {
        return Ok(CheckedWrite::Changed(latest));
    }
    if latest.exists() {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "源文件为只读或已更换类型",
            ));
        }
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    let modified = temp
        .as_file()
        .metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    // Close the writer before publishing so Windows readers can open the new file immediately.
    let staged = temp.into_temp_path();
    if latest.exists() {
        staged.persist(path).map_err(|error| error.error)?;
    } else {
        staged
            .persist_noclobber(path)
            .map_err(|error| error.error)?;
    }
    Ok(CheckedWrite::Written(DiskStamp {
        modified,
        contents: Some(hash),
    }))
}

pub fn write_copy(path: &Path, buffer: &SaveBuffer) -> io::Result<()> {
    write_new(path, buffer).map(|_| ())
}

pub fn write_new(path: &Path, buffer: &SaveBuffer) -> io::Result<DiskStamp> {
    let (temp, hash) = stage(path, buffer)?;
    let modified = temp
        .as_file()
        .metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    temp.into_temp_path()
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    Ok(DiskStamp {
        modified,
        contents: Some(hash),
    })
}

fn stage(path: &Path, buffer: &SaveBuffer) -> io::Result<(NamedTempFile, blake3::Hash)> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "无法确定文件所在目录"))?;
    let mut temp = Builder::new()
        .prefix(".justmd-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    let mut hash = blake3::Hasher::new();
    if buffer.bom {
        let bom = b"\xEF\xBB\xBF";
        temp.write_all(bom)?;
        hash.update(bom);
    }
    for chunk in buffer.text.chunks() {
        temp.write_all(chunk.as_bytes())?;
        hash.update(chunk.as_bytes());
    }
    temp.as_file().sync_all()?;
    Ok((temp, hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{DocumentSession, TextEdit, TextPoint};

    #[test]
    fn streamed_revisions_match_every_utf8_split_and_preserve_bom() {
        for raw in [
            "",
            "\u{feff}",
            "A\r\nB\rC\n",
            "\u{feff}α中文🌊\r\n\u{10ffff}\0",
        ] {
            let bytes = raw.as_bytes();
            let expected = content_revision(bytes);
            for split in 0..=bytes.len() {
                let (left, right) = bytes.split_at(split);
                assert_eq!(
                    utf8_content_revision(left.chain(right)).unwrap(),
                    Some(expected)
                );
            }
        }
        for inside in 1..4 {
            let text = format!(
                "{}🌊{}",
                "a".repeat(REVISION_BUFFER - inside),
                "文".repeat(REVISION_BUFFER)
            );
            assert_eq!(
                utf8_content_revision(text.as_bytes()).unwrap(),
                Some(content_revision(text.as_bytes()))
            );
        }
    }

    #[test]
    fn revision_probes_handle_interrupted_short_reads_and_io_failure() {
        struct Bytes<'a>(&'a [u8], bool);
        impl Read for Bytes<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert!(buf.len() <= REVISION_BUFFER);
                self.1 = !self.1;
                if self.1 {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                self.0.read(&mut buf[..1])
            }
        }
        let raw = "\u{feff}字😀\r\n".as_bytes();
        assert_eq!(
            utf8_content_revision(Bytes(raw, false)).unwrap(),
            Some(content_revision(raw))
        );
        for malformed in [
            &[0xf0, 0x9f, 0x8c][..],
            &[0xed, 0xa0, 0x80],
            &[0xc0, 0x80],
            &[0xe4, 0x00],
            &[0x80],
            &[0xf4, 0x90, 0x80, 0x80],
        ] {
            assert_eq!(
                utf8_content_revision(Bytes(malformed, false)).unwrap(),
                None
            );
        }
        struct Failed;
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        for prefix in [raw, &[0xff][..]] {
            let error = utf8_content_revision(prefix.chain(Failed)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
    }

    #[test]
    fn standalone_tables_allow_only_attribute_free_line_breaks() {
        let raw = "| A<br>B | C |\n|---|---|\n| D<BR/>E<br />F | `<br>` &lt;br&gt; <br onmouseover=x> |\n\nOutside<br>table\n";
        let file = decode_markdown(raw.as_bytes().to_vec()).unwrap();
        let doc = DocumentSession::new("breaks.md".into(), file);
        let preview = doc.preview_layout().first_html;
        assert!(preview.contains("A&lt;br&gt;B"));
        assert!(!preview.contains("<br>"));
        let body = doc.save_buffer().render_html(|_| None);
        assert!(body.contains("A<br>B"));
        assert!(body.contains("D<br>E<br>F"));
        assert!(body.contains("<code>&lt;br&gt;</code> &lt;br&gt; &lt;br onmouseover=x&gt;"));
        assert!(body.contains("Outside&lt;br&gt;table"));
        assert_eq!(body.matches("<br>").count(), 3);
        assert_eq!(doc.text(), raw);
    }

    #[test]
    fn html_export_resolves_reference_images_without_rewriting_links() {
        let file = decode_markdown(
            b"![Alt][asset] and [Link](https://example.invalid/note)\n\n[asset]: ./assets/local%20image.png\n".to_vec(),
        )
        .unwrap();
        let document = DocumentSession::new("test.md".into(), file);
        let mut paths = Vec::new();
        let rendered = document.save_buffer().render_html(|path| {
            paths.push(path.to_owned());
            Some("data:image/png;base64,AA==".into())
        });
        assert_eq!(paths, ["./assets/local%20image.png"]);
        assert!(rendered.contains("src=\"data:image/png;base64,AA==\""));
        assert!(rendered.contains("href=\"https://example.invalid/note\""));
        assert!(document.text().contains("![Alt][asset]"));
    }

    fn edited(path: &Path, snapshot: &DiskSnapshot) -> DocumentSession {
        let mut document = DocumentSession::new(path.to_owned(), snapshot.markdown().unwrap());
        document
            .apply_edits(
                0,
                vec![TextEdit {
                    from: TextPoint { line: 2, column: 0 },
                    to: TextPoint { line: 2, column: 0 },
                    insert: "编辑😀\n".into(),
                }],
            )
            .unwrap();
        document
    }

    #[test]
    fn saving_and_copying_preserve_bom_and_original_line_endings() {
        let dir = tempfile::tempdir().unwrap();
        for (index, (bom, break_text)) in [(true, "\r\n"), (false, "\n")].into_iter().enumerate() {
            let path = dir.path().join(format!("source-{index}.md"));
            let prefix = if bom { "\u{feff}" } else { "" };
            fs::write(&path, format!("{prefix}# 文件{break_text}正文{break_text}")).unwrap();
            let before = DiskSnapshot::read(&path).unwrap();
            let document = edited(&path, &before);
            let buffer = document.save_buffer();
            let CheckedWrite::Written(stamp) = write_checked(&path, before.stamp, &buffer).unwrap()
            else {
                panic!("unexpected conflict");
            };
            let expected = format!("{prefix}# 文件{break_text}编辑😀{break_text}正文{break_text}");
            assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
            assert!(
                DiskSnapshot::read(&path)
                    .unwrap()
                    .stamp
                    .matches_contents(stamp)
            );
            let copy = dir.path().join(format!("copy-{index}.md"));
            write_copy(&copy, &buffer).unwrap();
            assert_eq!(fs::read(&copy).unwrap(), expected.as_bytes());
            assert_eq!(document.path, path);
            assert_eq!(
                write_copy(&copy, &buffer).unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
        }
    }

    #[test]
    fn a_stale_write_or_io_failure_preserves_both_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.md");
        fs::write(&path, "# 文件\n正文\n").unwrap();
        let before = DiskSnapshot::read(&path).unwrap();
        let edited = edited(&path, &before);
        let buffer = edited.save_buffer();
        let external = "# 已被外部修改\n正文\n";
        fs::write(&path, external).unwrap();
        let CheckedWrite::Changed(latest) = write_checked(&path, before.stamp, &buffer).unwrap()
        else {
            panic!("unexpected overwrite");
        };
        assert_eq!(latest.markdown().unwrap().text, external);
        let original_permissions = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original_permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        let result = write_checked(&path, latest.stamp, &buffer);
        fs::set_permissions(&path, original_permissions).unwrap();
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::PermissionDenied));
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        assert!(edited.text().contains("编辑😀"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
