//! Resolve references against the opened document, never against the process cwd.
use crate::ReadingDocument;
use justmd_core::storage::supports_markdown_path;
use percent_encoding::percent_decode_str;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use std::{fs::File, io::Read};

const IMAGE_LIMIT: u64 = 20 * 1024 * 1024;
const INVALID: &str = "无法打开这个链接。";
const OUTSIDE: &str = "仅能打开文档所在文件夹及子目录中的本地文件。";

#[derive(Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Heading(usize),
    Position(usize),
    Document(PathBuf),
    Web(String),
}

fn decode(value: &str) -> Result<String, String> {
    let text = percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| INVALID)?;
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(INVALID.into());
    }
    Ok(text.into_owned())
}

fn local(root: &Path, href: &str, allowed: fn(&Path) -> bool) -> Result<PathBuf, String> {
    let decoded = decode(href.split(['?', '#']).next().unwrap_or_default())?;
    let path = Path::new(&decoded);
    if decoded.contains([':', '\\'])
        || !path
            .components()
            .all(|p| matches!(p, Component::Normal(_) | Component::CurDir))
        || !allowed(path)
    {
        return Err(OUTSIDE.into());
    }
    let target = root
        .join(path)
        .canonicalize()
        .map_err(|_| "没有找到本地文件。")?;
    if !target.starts_with(root) || !target.is_file() || !allowed(&target) {
        return Err(OUTSIDE.into());
    }
    Ok(target)
}

pub(crate) fn image_type(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "avif"
            )
        })
}

fn image_path(root: &Path, href: &str) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err(OUTSIDE.into());
    }
    let path = local(root, href, image_type)?;
    let file = fs::metadata(&path).map_err(|_| "无法读取图片。")?;
    if file.len() > IMAGE_LIMIT {
        return Err("图片超过 20 MiB。".into());
    }
    Ok(path)
}

pub(crate) fn read_image(root: &Path, href: &str) -> Option<Vec<u8>> {
    let path = image_path(root, href).ok()?;
    let file = File::open(path).ok()?;
    let mut data = Vec::new();
    file.take(IMAGE_LIMIT + 1).read_to_end(&mut data).ok()?;
    (!data.is_empty() && data.len() as u64 <= IMAGE_LIMIT).then_some(data)
}

/// An editor may outlive its initial immutable document snapshot. Retain only
/// the document's directory and use the same scoped resolver as the reader.
#[derive(Clone)]
pub struct ImageResolver(PathBuf);

impl ImageResolver {
    pub fn resolve(&self, href: &str) -> Result<PathBuf, String> {
        image_path(&self.0, href)
    }
}

impl ReadingDocument {
    pub fn image_resolver(&self) -> Option<ImageResolver> {
        if !self.root.is_absolute()
            || (self.revision == 0 && (!self.path().is_absolute() || !self.path().is_file()))
        {
            return None;
        }
        // A freshly published draft was projected before the create-only
        // write. Its directory can still lack the canonical Windows prefix.
        self.root.canonicalize().ok().map(ImageResolver)
    }

    pub fn image_path(&self, href: &str) -> Result<PathBuf, String> {
        image_path(&self.root, href)
    }

    pub fn resolve_link(&self, href: &str) -> Result<LinkTarget, String> {
        if let Some(&offset) = self.elements.notes.get(href) {
            return Ok(LinkTarget::Position(offset));
        }
        if let Some(fragment) = href.strip_prefix('#') {
            let key = decode(fragment)?.to_lowercase();
            let index = self.headings.iter().position(|h| h.id == key).or_else(|| {
                self.headings
                    .iter()
                    .position(|h| h.title.to_lowercase() == key)
            });
            return index
                .map(LinkTarget::Heading)
                .ok_or_else(|| "没有找到对应标题。".into());
        }
        if href.contains(':') {
            let url = url::Url::parse(href).map_err(|_| INVALID)?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.has_host()
                || !href
                    .split_once(':')
                    .is_some_and(|(_, part)| part.starts_with("//"))
                || href.contains('\\')
                || href.chars().any(char::is_control)
            {
                return Err("只支持 HTTP 和 HTTPS 网页链接。".into());
            }
            return Ok(LinkTarget::Web(url.into()));
        }
        local(&self.root, href, supports_markdown_path).map(LinkTarget::Document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_anchors_web_and_local_markdown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.md");
        fs::write(&path, "# 文档 A\n\n## 同名\n\n## 同名\n").unwrap();
        let other = dir.path().join("hello world.markdown");
        fs::write(&other, "Hello").unwrap();
        let doc = ReadingDocument::open(&path).unwrap();
        assert_eq!(doc.resolve_link("#文档%20A"), Ok(LinkTarget::Heading(0)));
        assert_eq!(doc.resolve_link("#同名-1"), Ok(LinkTarget::Heading(2)));
        assert_eq!(
            doc.resolve_link("hello%20world.markdown"),
            Ok(LinkTarget::Document(other.canonicalize().unwrap()))
        );
        assert_eq!(
            doc.resolve_link("https://example.org/"),
            Ok(LinkTarget::Web("https://example.org/".into()))
        );
        for bad in [
            "#none",
            "javascript:alert(1)",
            "file:///tmp/a.md",
            "ms-settings:foo",
            "//example.org/a.md",
            "http:bad",
            "missing.md",
            "https://bad\nexample.com",
        ] {
            assert!(doc.resolve_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn attachments_are_local_bounded_and_confined_even_through_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("docs");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.md"), "test").unwrap();
        let doc = ReadingDocument::open(&root.join("a.md")).unwrap();
        let resolver = doc.image_resolver().unwrap();
        let draft = ReadingDocument::edited(Path::new("unsaved.md"), "", "", false, 0).unwrap();
        assert!(draft.image_resolver().is_none());
        fs::write(root.join("图 1.PNG"), b"ok").unwrap();
        fs::write(dir.path().join("private.png"), b"secret").unwrap();
        assert_eq!(read_image(&doc.root, "./图%201.PNG").unwrap(), b"ok");
        assert_eq!(
            resolver.resolve("./图%201.PNG"),
            doc.image_path("./图%201.PNG")
        );
        for bad in [
            "../private.png",
            "%2E%2E/private.png",
            "https://example.org/test.png",
            "a.md",
            "data:image/png,x",
            "missing.png",
            "file:///etc/passwd",
            "//server/share/image.png",
            r"\\host\img.png",
        ] {
            assert!(doc.image_path(bad).is_err(), "{bad}");
            assert!(resolver.resolve(bad).is_err(), "{bad}");
        }
        File::create(root.join("large.png"))
            .unwrap()
            .set_len(IMAGE_LIMIT + 1)
            .unwrap();
        assert!(doc.image_path("large.png").is_err());
        assert!(resolver.resolve("large.png").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("private.png"), root.join("link.png"))
                .unwrap();
            assert!(doc.image_path("link.png").is_err());
            assert!(resolver.resolve("link.png").is_err());
        }
    }
}
