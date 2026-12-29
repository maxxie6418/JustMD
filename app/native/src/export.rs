//! Render a frozen editor snapshot. Never save the current document or
//! change its disk version as a side effect of exporting.
use base64::{Engine, engine::general_purpose::STANDARD};
use justmd_core::disk::{self, SaveBuffer};
use std::{io::Write, path::Path};

mod diagrams;

pub fn export_html(path: &Path, source: &str, target: &Path) -> Result<(), String> {
    if !target
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
        || path == target
    {
        return Err("请为 HTML 副本选择新的 .html 文件名。".into());
    }
    let parent = target.parent().ok_or("找不到导出目录。")?;
    let root = path.parent().and_then(|p| p.canonicalize().ok());
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    // Bound total embedded data as well as each individual attachment.
    let mut remaining = 64 * 1024 * 1024usize;
    let mut overflow = false;
    let body = SaveBuffer::from_markdown(source, false).render_html(|href| {
        if overflow {
            return None;
        }
        let data = crate::resources::read_image(root.as_ref()?, href)?;
        if data.len() > remaining {
            overflow = true;
            return None;
        }
        remaining -= data.len();
        let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if data.starts_with(b"\xff\xd8\xff") {
            "jpeg"
        } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
            "gif"
        } else if data.starts_with(b"BM") {
            "bmp"
        } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
            "webp"
        } else if data.get(4..12) == Some(b"ftypavif") {
            "avif"
        } else {
            return None;
        };
        Some(format!(
            "data:image/{mime};base64,{}",
            STANDARD.encode(data)
        ))
    });
    if overflow {
        return Err("内嵌图片合计超过 64 MiB，未生成 HTML。".into());
    }
    let body = diagrams::render(body);
    let page = disk::export_html(&title, &body);
    let error = |e: std::io::Error| format!("无法导出 HTML（{e}）。");
    let mut stage = tempfile::Builder::new()
        .prefix(".justmd-export-")
        .tempfile_in(parent)
        .map_err(error)?;
    stage.write_all(page.as_bytes()).map_err(error)?;
    stage.as_file().sync_all().map_err(error)?;
    stage
        .persist_noclobber(target)
        .map_err(|e| error(e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    const ADVANCED: &str = include_str!("../examples/advanced.md");

    #[test]
    fn native_diagrams_are_inline_and_keep_the_standalone_policy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("advanced.md");
        let target = dir.path().join("副本.html");
        fs::write(&path, "原件").unwrap();
        export_html(&path, ADVANCED, &target).unwrap();
        let html = fs::read_to_string(target).unwrap();
        assert_eq!(html.matches("<svg ").count(), 2);
        assert_eq!(html.matches("</svg>").count(), 2);
        assert_eq!(html.matches("viewBox=").count(), 2);
        for needle in [
            "<polygon ",
            "stroke-dasharray=",
            ">记录数据</text>",
            ">确认归档</text>",
            "白石滩<br>东侧样点",
            "<math ",
            "<table",
            "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:",
        ] {
            assert!(html.contains(needle), "missing {needle}");
        }
        for forbidden in [
            "<script",
            "<foreignObject",
            "<iframe",
            "language-mermaid",
            "javascript:",
        ] {
            assert!(!html.contains(forbidden), "unexpected {forbidden}");
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "原件");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn toc_and_reference_destinations_survive_file_export() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("目录.md");
        let dest = path.with_extension("html");
        let src = "# 同名\n\n[TOC]\n\n## 同名\n\n[说明][a]\n\n[a]: https://example.org/manual";
        fs::write(&path, src).unwrap();
        let doc = crate::ReadingDocument::open(&path).unwrap();
        assert!(doc.display.contains("说明") && !doc.display.contains("[a]"));
        for target in ["#同名", "#同名-1", "https://example.org/manual"] {
            assert!(doc.resolve_link(target).is_ok(), "{target}");
        }
        export_html(&path, src, &dest).unwrap();
        let html = fs::read_to_string(dest).unwrap();
        for target in [
            "id=\"同名\"",
            "id=\"同名-1\"",
            "href=\"#同名-1\"",
            "href=\"https://example.org/manual\"",
        ] {
            assert!(html.contains(target), "missing {target} in {html}");
        }
        assert_eq!(fs::read_to_string(path).unwrap(), src);
    }

    #[test]
    fn diagrams_keep_untrusted_labels_as_text_and_preserve_unsupported_fences() {
        let input = r#"> ~~~Mermaid
> flowchart LR
> A["a & b <script>alert(1)</script>"] --> B["&lt;literal&gt;"]
> ~~~

~~~mermaid
graph TD
A-->B
click B "javascript:alert(1)"
~~~

~~~rust
flowchart LR
A-->B
~~~

<pre><code class="language-mermaid">flowchart LR
A-->B</code></pre>

~~~mermaid
sequenceDiagram
actor A as 客人
A->>B: </text></svg><img src=x onerror=alert(2)>
~~~
"#;
        let raw = SaveBuffer::from_markdown(input, false).render_html(|_| None);
        let html = diagrams::render(raw);
        assert_eq!(html.matches("<svg ").count(), 2, "{html}");
        assert_eq!(html.matches("</svg>").count(), 2);
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;</text>"));
        assert!(html.contains("&amp;lt;literal&amp;gt;</text>"));
        assert!(
            html.contains("&lt;/text&gt;&lt;/svg&gt;&lt;img src=x onerror=alert(2)&gt;</text>")
        );
        assert!(html.contains("<ellipse "));
        assert!(!html.contains("<script") && !html.contains("<img"));
        assert!(html.contains("<pre><code class=\"language-mermaid\">graph TD"));
        assert!(html.contains("<pre><code class=\"language-rust\">flowchart LR"));
        assert!(html.contains("&lt;pre&gt;&lt;code"));
    }

    #[test]
    fn unsupported_diagrams_and_exhausted_budgets_preserve_code() {
        let block =
            |source: &str| format!("<pre><code class=\"language-mermaid\">{source}</code></pre>");
        let missing = block("mindmap\n  root");
        let large = block(&"x".repeat(16 * 1024 + 1));
        let valid = block("graph LR\nA--&gt;B");
        let html = format!("before{large}{}{valid}after", missing.repeat(1024));
        assert_eq!(diagrams::render(html.clone()), html);
    }

    #[test]
    #[ignore = "writes a temporary standalone sample for an offline browser check"]
    fn export_advanced_sample() {
        let dir = tempfile::Builder::new()
            .prefix("JustMD-offline-")
            .tempdir()
            .unwrap();
        let target = dir.path().join("advanced.html");
        export_html(&dir.path().join("advanced.md"), ADVANCED, &target).unwrap();
        println!("Saved {}", target.display());
        let _ = dir.keep();
    }

    #[test]
    fn offline_export_is_a_new_file_from_the_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A&B.md");
        let dest = dir.path().join("文档.html");
        fs::write(&path, "磁盘").unwrap();
        fs::write(dir.path().join("a.png"), b"\x89PNG\r\n\x1a\nabc").unwrap();
        let src = "# 草稿\n\n![本地][x]\n\n[x]: a.png\n\n$\\frac{1}{3}$\n\n|甲|乙|\n|-|-|\n|丙|丁|\n\n<script>alert(1)</script>";
        export_html(&path, src, &dest).unwrap();
        let html = fs::read_to_string(&dest).unwrap();
        for needle in [
            "A&amp;B",
            "草稿",
            "data:image/png;base64,",
            "<math ",
            "<table",
            "&lt;script&gt;",
        ] {
            assert!(html.contains(needle), "{needle} missing from {html}");
        }
        assert!(!html.contains("<script>"));
        assert!(export_html(&path, "new", &dest).is_err());
        assert!(export_html(&path, "new", &path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "磁盘");
        assert_eq!(fs::read_to_string(&dest).unwrap(), html);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }
}
