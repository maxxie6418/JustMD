//! Small offline subset of Mermaid. Parse the *whole* diagram before drawing.
//! Unknown syntax falls back to Markdown code, so a partial graph never hides
//! directives, branches, or messages. Labels are always plain text.
use crate::scene::{Face, Ink, Scene, Shape};

mod flow;
mod sequence;

pub fn render(source: &str) -> Option<Scene> {
    if source.len() > 16 * 1024
        || source
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return None;
    }
    let mut statements = Vec::new();
    for line in source.lines().map(str::trim) {
        if line.starts_with("%%{") {
            return None;
        }
        if line.starts_with("%%") {
            continue;
        }
        // A semicolon also ends a statement unless inside a quoted label.
        let mut quoted = false;
        for statement in line
            .split(|c| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == ';' && !quoted
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if statements.len() >= 192 {
                return None;
            }
            statements.push(statement);
        }
    }
    let (&header, body) = statements.split_first()?;
    if header == "sequenceDiagram" {
        return sequence::draw(body);
    }
    let mut words = header.split_whitespace();
    if !matches!(words.next()?, "graph" | "flowchart") {
        return None;
    }
    let direction = words.next().unwrap_or("TB");
    if words.next().is_some() {
        return None;
    }
    flow::draw(body, direction)
}

fn scene(width: f32, height: f32) -> Option<Scene> {
    (width <= 4096.0 && height <= 4096.0).then(|| Scene::new(width, height, height))
}

fn label(raw: &str) -> Option<&str> {
    let s = raw.trim();
    let value = match s.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"')?,
        None => s,
    };
    (!value.is_empty() && value.chars().count() <= 128 && !value.contains('"')).then_some(value)
}

fn identifier<'a>(source: &mut &'a str) -> Option<&'a str> {
    let s = source.trim_start();
    let mut len = 0;
    for (idx, c) in s.char_indices() {
        if c.is_alphanumeric()
            || c == '_'
            || (idx > 0 && c == '-' && s[idx + 1..].starts_with(char::is_alphanumeric))
        {
            len = idx + c.len_utf8();
        } else {
            break;
        }
    }
    if len == 0 || len > 128 {
        return None;
    }
    *source = s[len..].trim_start();
    Some(&s[..len])
}

// Estimate natural widths without loading fonts or using platform text APIs.
// Each native host then fits its actual glyphs into the allocated rectangle.
fn width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | ' ' | '.' | ',' | ':' => 0.36,
            'W' | 'M' | 'w' | 'm' => 0.90,
            c if c.is_ascii() => 0.61,
            _ => 1.0,
        })
        .sum::<f32>()
        * size
}

type Point = (f32, f32);

fn stroke(canvas: &mut Scene, points: &[Point], weight: f32, dashed: bool, arrow: bool) {
    for pair in points.windows(2) {
        let [(x, y), (u, v)] = pair else {
            unreachable!()
        };
        if x != u || y != v {
            canvas.line(*x, *y, *u, *v, weight, Ink::Muted, dashed);
        }
    }
    if arrow && let [.., (x, y), (u, v)] = points {
        let dx = u - x;
        let dy = v - y;
        let scale = 1. / dx.hypot(dy).max(1.);
        for side in [-4., 4.] {
            canvas.line(
                *u,
                *v,
                u - (dx * 7. + dy * side) * scale,
                v - (dy * 7. - dx * side) * scale,
                weight + 0.3,
                Ink::Muted,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Primitive;

    fn checked(source: &str) -> Scene {
        let scene = render(source).unwrap_or_else(|| panic!("source fallback: {source}"));
        let inside = |x: f32, y: f32| {
            assert!(
                x >= -0.01 && y >= -0.01 && x <= scene.width + 0.01 && y <= scene.height + 0.01,
                "{x},{y} outside {}×{} in {source}",
                scene.width,
                scene.height
            );
        };
        for item in &scene.items {
            match *item {
                Primitive::Shape { x, y, w, h, .. } | Primitive::Text { x, y, w, h, .. } => {
                    inside(x, y);
                    inside(x + w, y + h);
                }
                Primitive::Line { x1, y1, x2, y2, .. } => {
                    inside(x1, y1);
                    inside(x2, y2);
                }
            }
        }
        scene
    }

    fn text_pos(scene: &Scene, label: &str) -> Point {
        scene
            .items
            .iter()
            .find_map(|item| match item {
                Primitive::Text { text, x, y, .. } if text == label => Some((*x, *y)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing label {label}"))
    }

    #[test]
    fn branch_labels_and_quoted_unicode() {
        let scene = checked(
            r#"flowchart LR
            open["打开样例"] --> view["检查排版"]
            view --> change{"切换主题？"}
            change -->|是| compare["比较显示"]
            change -->|否| edit["试用工具栏"]"#,
        );
        assert!(text_pos(&scene, "是").1 < text_pos(&scene, "否").1);
        assert!(text_pos(&scene, "打开样例").0 < text_pos(&scene, "切换主题？").0);
        assert!(scene.items.iter().any(|item| matches!(
            item,
            Primitive::Shape {
                shape: Shape::Diamond,
                ..
            }
        )));
    }

    #[test]
    fn directions_cycles_and_fan_out() {
        for direction in ["LR", "RL", "TB", "TD", "BT"] {
            let scene = checked(&format!(
                r#"graph {direction}; A(["x;y"]) -- test --> B((终)); B -. 回退 .-> A"#
            ));
            let (x, y) = text_pos(&scene, "x;y");
            let (u, v) = text_pos(&scene, "终");
            assert!(match direction {
                "LR" => x < u,
                "RL" => x > u,
                "BT" => y > v,
                _ => y < v,
            });
            assert!(
                scene
                    .items
                    .iter()
                    .any(|p| matches!(p, Primitive::Line { dashed: true, .. }))
            );
            checked(&format!(
                "graph {direction}; foo-1 --> B & C --> D; D -->|回到开始并重复执行流程| D"
            ));
        }
    }

    #[test]
    fn sequence_aliases_self_calls_and_returns() {
        let scene = checked(
            "sequenceDiagram\r\n participant U as 用户\r\n participant T as Typora\r\n U->>T: 打开 Markdown\r\n T-->>U: 显示渲染结果",
        );
        assert!(text_pos(&scene, "用户").0 < text_pos(&scene, "Typora").0);
        assert!(text_pos(&scene, "打开 Markdown").1 < text_pos(&scene, "显示渲染结果").1);
        let scene = checked(
            "sequenceDiagram\nactor A as 读者\nautonumber\nA->>A: hello\nNote over A,B: ready\nB-->>B: done",
        );
        assert!(text_pos(&scene, "1. hello").1 < text_pos(&scene, "2. done").1);
        text_pos(&scene, "ready");
        text_pos(&scene, "读者");
    }

    #[test]
    fn unsafe_unsupported_or_excessive_syntax_keeps_source() {
        for source in [
            "pie\n title nope",
            "%%{init: {}}%%\ngraph LR; A-->B",
            "graph LR; A --> B; click B \"https://example.org\"",
            "flowchart TD\nA -->> B",
            "graph LR; A-->B[unfinished",
            "graph LR; A-->|unfinished B",
            "sequenceDiagram\nU->>T: hi\nloop 10 times",
            "sequenceDiagram\nA->>+B: bad",
            "graph bad; A",
            "graph LR; 😀",
            "flowchart",
            "",
        ] {
            assert!(render(source).is_none(), "{source}");
        }
        let many = (0..49)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join("-->");
        assert!(render(&format!("graph TD; {many}")).is_none());
        assert!(render(&"x".repeat(16_385)).is_none());
    }
}
