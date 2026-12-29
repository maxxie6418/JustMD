//! Static vector output from the same bounded scene as the native viewers.
//! No author-supplied SVG, foreign content, scripts or external assets.
use crate::{Face, FigureKind, Ink, Primitive, Scene, Shape, appearance::Theme, scene::Budget};
use std::fmt::Write;

// SaveBuffer escapes raw source HTML. Only its generated fenced code tags
// match this exact structure. If that contract changes, leave the code alone.
const START: &str = "<pre><code class=\"language-";
const END: &str = "</code></pre>";

pub(super) fn render(html: String) -> String {
    let mut budget = Budget::default();
    let mut result = String::new();
    let mut pending = html.as_str();
    let mut rest = pending;
    while let Some((_, after)) = rest.split_once(START) {
        let Some((language, body)) = after.split_once("\">") else {
            break;
        };
        let Some((escaped, tail)) = body.split_once(END) else {
            break;
        };
        rest = tail;
        if !language.eq_ignore_ascii_case("mermaid")
            || escaped.contains('<')
            || escaped.len() > 5 * 16 * 1024
        {
            continue;
        }
        // Decode pulldown-cmark body text exactly once, including arrowheads.
        // Ampersands go last so literal "&lt;" labels remain literal.
        let source = escaped
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        if let Some(scene) = budget.render(&source, FigureKind::Mermaid) {
            let start = pending.len() - after.len() - START.len();
            result.push_str(&pending[..start]);
            append_svg(&mut result, &scene, &source);
            pending = tail;
        }
    }
    if result.is_empty() {
        return html;
    }
    result.push_str(pending);
    result
}

fn color(ink: Ink) -> String {
    let p = Theme::Light.palette(false);
    let value = match ink {
        Ink::Text => p.foreground,
        Ink::Muted => p.secondary,
        Ink::Accent => p.accent,
        Ink::Border => p.separator,
        Ink::Panel => p.chrome,
        Ink::Paper => p.background,
        Ink::Tint => {
            let channel = |shift: u32| {
                (((p.accent >> shift) & 255u32) + 7 * ((p.background >> shift) & 255u32)) / 8
            };
            (channel(16) << 16) | (channel(8) << 8) | channel(0)
        }
        Ink::Clear => return "none".into(),
    };
    format!("#{value:06x}")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn append_svg(output: &mut String, scene: &Scene, source: &str) {
    let width = scene.width;
    let height = scene.height;
    write!(output, r#"<svg xmlns="http://www.w3.org/2000/svg" class="document-mermaid" role="img" width="{width}" height="{height}" viewBox="0 0 {width} {height}" style="display:block;max-width:100%;height:auto;margin:1em auto;break-inside:avoid" text-anchor="middle" dominant-baseline="central"><title>Mermaid 图表</title><desc>{}</desc>"#, escape(source)).unwrap();
    for part in &scene.items {
        match *part {
            Primitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke,
                ink,
                dashed,
            } => {
                let dash = if dashed {
                    r#" stroke-dasharray="5 4""#
                } else {
                    ""
                };
                write!(output, r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{}" stroke-width="{stroke}"{dash}/>"#, color(ink)).unwrap();
            }
            Primitive::Shape {
                shape,
                x,
                y,
                w,
                h,
                stroke,
                outline,
                fill,
            } => {
                let (cx, cy) = (x + w / 2., y + h / 2.);
                match shape {
                    Shape::Ellipse => write!(
                        output,
                        r#"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}""#,
                        w / 2.,
                        h / 2.
                    ),
                    Shape::Diamond => write!(
                        output,
                        r#"<polygon points="{cx},{y} {},{cy} {cx},{} {x},{cy}""#,
                        x + w,
                        y + h
                    ),
                    Shape::Rect | Shape::Round | Shape::Capsule => {
                        let radius = match shape {
                            Shape::Round => 7.,
                            Shape::Capsule => h / 2.,
                            _ => 0.,
                        };
                        write!(
                            output,
                            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}""#
                        )
                    }
                }
                .unwrap();
                write!(
                    output,
                    r#" fill="{}" stroke="{}" stroke-width="{stroke}"/>"#,
                    color(fill),
                    color(outline)
                )
                .unwrap();
            }
            Primitive::Text {
                ref text,
                x,
                y,
                w,
                h,
                size,
                face,
                ink,
            } => {
                let (cx, cy) = (x + w / 2., y + h / 2.);
                let variant = match face {
                    Face::Bold => r#" font-weight="600""#,
                    Face::Italic => r#" font-style="italic""#,
                    Face::Math => r#" font-family="math""#,
                    Face::Regular => "",
                };
                write!(
                    output,
                    r#"<text x="{cx}" y="{cy}" fill="{}" font-size="{size}"{variant}>{}</text>"#,
                    color(ink),
                    escape(text)
                )
                .unwrap();
            }
        }
    }
    output.push_str("</svg>");
}
