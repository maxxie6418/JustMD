//! Lay out the non-executable subset of TeX used by the native reader.
//! Coordinates inside each box are relative to the math axis (the bar in a
//! fraction). The final scene also reports the Latin baseline for inline use.

use crate::scene::{Face, Ink, Scene};
use pulldown_latex::{
    Parser, Storage,
    event::{
        ArrayColumn, ColumnAlignment, Content, Dimension, DimensionUnit, EnvironmentFlow, Event,
        Font, Grouping, ScriptPosition, ScriptType, StateChange, Style, Visual,
    },
};
use std::vec::IntoIter;

pub fn render(source: &str, display: bool) -> Option<Scene> {
    // Never invoke the macro expander on user definitions. Bound parser
    // input, number of output operations and recursive layout separately.
    const DEFINITIONS: [&str; 6] = [
        "def",
        "let",
        "futurelet",
        "newcommand",
        "renewcommand",
        "providecommand",
    ];
    if source.len() > 4096 || source.contains('\0') {
        return None;
    }
    // The parser handles unbraced control-sequence arguments recursively
    // before it yields its first event. The event limit alone cannot bound
    // that stack, especially on native worker threads.
    let mut controls = 0;
    for tail in source.split("\\\\").flat_map(|row| row.split('\\').skip(1)) {
        let word = tail.split(|c: char| !c.is_ascii_alphabetic()).next()?;
        if !word.is_empty() {
            controls += 1;
            if controls > 16 || DEFINITIONS.contains(&word) {
                return None;
            }
        }
    }
    let storage = Storage::new();
    let mut events = Vec::new();
    for event in Parser::new(source, &storage) {
        if events.len() >= 768 {
            return None;
        }
        events.push(event.ok()?);
    }
    let style = Typeset {
        em: if display { 18.0 } else { 16.0 },
        display,
        font: None,
        depth: 0,
    };
    let mut events = events.into_iter();
    let layout = style.row(&mut events)?;
    if events.len() != 0
        || layout.marks.is_empty()
        || !(0.0..=4096.0).contains(&layout.width)
        || layout.up + layout.down > 1400.0
    {
        return None;
    }
    // Preserve the baseline even when an explicit empty base carries the
    // only visible text, as in {}^{14}C.
    let axis = layout.up.max(style.em * 0.5) + 1.5;
    let mut scene = Scene::new(
        layout.width + 4.0,
        axis + layout.down.max(style.em * 0.4) + 1.5,
        axis + style.em * 0.25,
    );
    for (x, y, mark) in layout.marks {
        let (x, y) = (x + 2.0, y + axis);
        match mark {
            Mark::Glyph(text, face, width, size) => scene.text(
                &text,
                x,
                y - size * 0.6,
                width,
                size * 1.2,
                size,
                face,
                Ink::Text,
            ),
            Mark::Rule(dx, dy, stroke) => {
                scene.line(x, y, x + dx, y + dy, stroke, Ink::Text, false)
            }
        }
    }
    Some(scene)
}

enum Mark {
    Glyph(String, Face, f32, f32),
    Rule(f32, f32, f32),
}

#[derive(Default)]
struct Layout {
    width: f32,
    up: f32,
    down: f32,
    marks: Vec<(f32, f32, Mark)>,
}

impl Layout {
    fn put(&mut self, child: Self, x: f32, y: f32) {
        self.up = self.up.max(child.up - y);
        self.down = self.down.max(child.down + y);
        self.width = self.width.max(x + child.width);
        self.marks
            .extend(child.marks.into_iter().map(|(u, v, m)| (u + x, v + y, m)));
    }

    fn rule(&mut self, x: f32, y: f32, dx: f32, dy: f32, thickness: f32) {
        self.up = self.up.max(-y).max(-y - dy);
        self.down = self.down.max(y).max(y + dy);
        self.width = self.width.max(x).max(x + dx);
        self.marks.push((x, y, Mark::Rule(dx, dy, thickness)));
    }

    fn glyph(text: &str, face: Face, size: f32, padding: f32) -> Self {
        // Both hosts center the actual glyph and fit it to this advance.
        let width = text
            .chars()
            .map(|c| match c {
                'i' | 'l' | 'j' | '.' | ',' | ' ' | '!' | ':' | ';' | '|' => 0.33,
                '(' | ')' | '[' | ']' | 'f' | 'r' | 't' => 0.41,
                'a'..='z' | '0'..='9' if !matches!(c, 'm' | 'w') => 0.54,
                'm' | 'w' | 'M' | 'W' => 0.93,
                '∫' | '∮' => 0.47,
                '∑' | '∏' | '∐' | '∞' | '→' | '⇐' | '↔' | '⇒' => 0.96,
                '\u{2e80}'.. => 1.02,
                _ => 0.75,
            })
            .sum::<f32>()
            * size;
        Self {
            width: width + 2.0 * padding,
            up: 0.60 * size,
            down: 0.60 * size,
            marks: vec![(
                padding,
                0.0,
                Mark::Glyph(text.to_owned(), face, width, size),
            )],
        }
    }

    fn delimit(mut self, left: Option<char>, right: Option<char>, em: f32) -> Self {
        let size = (self.up + self.down).max(em);
        let center = (self.down - self.up) * 0.5;
        let mut pair = Self::default();
        for (char, before) in [(left, true), (right, false)] {
            if let Some(c) = char {
                let width = pair.width;
                if matches!(c, '[' | ']' | '|' | '‖') {
                    let x = width + em * if c == ']' { 0.34 } else { 0.1 };
                    pair.rule(x, center - size / 2.0, 0.0, size, 1.0);
                    if c == '‖' {
                        pair.rule(x + em * 0.15, center - size / 2.0, 0.0, size, 1.0);
                    } else if c != '|' {
                        let arm = if before { 0.24 } else { -0.24 } * em;
                        for y in [-size / 2.0, size / 2.0] {
                            pair.rule(x, center + y, arm, 0.0, 1.0);
                        }
                    }
                    pair.width = width + em * 0.44;
                } else {
                    pair.put(
                        Self::glyph(&c.to_string(), Face::Math, size, 0.0),
                        width,
                        center,
                    );
                }
            }
            if before {
                pair.put(std::mem::take(&mut self), pair.width, 0.0);
            }
        }
        pair
    }
}

#[derive(Clone, Copy)]
struct Typeset {
    em: f32,
    display: bool,
    font: Option<Font>,
    depth: u8,
}

impl Typeset {
    fn row(mut self, events: &mut IntoIter<Event<'_>>) -> Option<Layout> {
        let mut row = Layout::default();
        let mut x = 0.0_f32;
        while !matches!(
            events.as_slice().first(),
            None | Some(Event::End | Event::EnvironmentFlow(_))
        ) {
            match events.as_slice().first() {
                Some(Event::StateChange(change)) => {
                    match change {
                        StateChange::Font(font) => self.font = *font,
                        StateChange::Style(style) => self.display = *style == Style::Display,
                        _ => return None,
                    }
                    events.next();
                }
                Some(Event::Space {
                    width,
                    height: None,
                    depth: None,
                }) => {
                    let Dimension { value, unit } = (*width)?;
                    let em = match unit {
                        DimensionUnit::Em => value,
                        DimensionUnit::Mu => value / 18.0,
                        DimensionUnit::Ex => value * 0.45,
                        _ => return None,
                    };
                    if !(-0.25..=8.0).contains(&em) {
                        return None;
                    }
                    x = (x + self.em * em).max(0.0);
                    row.width = row.width.max(x);
                    events.next();
                }
                _ => {
                    let atom = self.atom(events)?;
                    let width = atom.width;
                    row.put(atom, x, 0.0);
                    x += width;
                }
            }
        }
        Some(row)
    }

    fn atom(mut self, events: &mut IntoIter<Event<'_>>) -> Option<Layout> {
        self.depth += 1;
        if self.depth > 24 {
            return None;
        }
        let em = self.em;
        let script = Self {
            em: (em * 0.72).max(9.0),
            display: false,
            ..self
        };
        match events.next()? {
            Event::Content(c) => self.content(c),
            Event::Begin(group) => {
                let result = match group {
                    Grouping::Normal => self.row(events)?,
                    Grouping::LeftRight(l, r) => self.row(events)?.delimit(l, r, em),
                    _ => self.matrix(group, events)?,
                };
                (events.next()? == Event::End).then_some(result)
            }
            Event::Script { ty, position } => {
                let base = self.atom(events)?;
                let limits = position == ScriptPosition::AboveBelow
                    || position == ScriptPosition::Movable && self.display;
                let mut whole = Layout::default();
                let mut scripts = Vec::new();
                for (above, skip) in [
                    (false, ScriptType::Superscript),
                    (true, ScriptType::Subscript),
                ] {
                    if ty == skip {
                        continue;
                    }
                    let edge = if above { base.up } else { base.down };
                    if position == ScriptPosition::AboveBelow
                        && let Some(Event::Content(Content::Ordinary {
                            content: '‾' | '_',
                        ..
                        })) = events.as_slice().first()
                    {
                        events.next();
                        let y = if above { -edge } else { edge };
                        whole.rule(0.0, y, base.width, 0.0, em * 0.055);
                        continue;
                    }
                    let child = script.atom(events)?;
                    let distance = if limits {
                        edge + if above { child.down } else { child.up }
                    } else {
                        (edge - 0.10 * em).max(0.45 * em)
                    };
                    whole.width = whole.width.max(child.width);
                    scripts.push((child, if above { -distance } else { distance }));
                }
                let w = whole.width.max(base.width);
                let x = if limits { (w - base.width) * 0.5 } else { 0.0 };
                let end = base.width;
                whole.put(base, x, 0.0);
                for (child, y) in scripts {
                    let x = if limits { (w - child.width) * 0.5 } else { end };
                    whole.put(child, x, y);
                }
                whole.width += em * 0.07;
                Some(whole)
            }
            Event::Visual(Visual::Fraction(thickness)) => {
                let inner = if self.display {
                    Self {
                        display: false,
                        ..self
                    }
                } else {
                    script
                };
                let top = inner.atom(events)?;
                let bottom = inner.atom(events)?;
                let width = top.width.max(bottom.width) + em * 0.3;
                let mut result = Layout::default();
                if thickness.is_none_or(|d| d.value > 0.0) {
                    result.rule(0.0, 0.0, width, 0.0, (em / 16.0).max(0.8));
                }
                for (part, direction) in [(top, -1.0), (bottom, 1.0)] {
                    let gap = if direction < 0.0 { part.down } else { part.up };
                    let x = (width - part.width) * 0.5;
                    result.put(part, x, direction * (gap + 0.07 * em));
                }
                result.width = width;
                Some(result)
            }
            Event::Visual(kind @ (Visual::SquareRoot | Visual::Root)) => {
                let radicand = self.atom(events)?;
                let mut result = Layout::default();
                if kind == Visual::Root {
                    let index = script.atom(events)?;
                    let y = -radicand.up * 0.65 - index.down;
                    result.put(index, 0.0, y);
                }
                let x = (result.width - em * 0.25).max(0.0);
                let top = -radicand.up - em * 0.08;
                let height = radicand.down - top;
                let stroke = (em * 0.065).max(0.9);
                result.rule(x, 0.0, em * 0.15, -em * 0.08, stroke);
                result.rule(
                    x + em * 0.15,
                    -em * 0.08,
                    em * 0.23,
                    radicand.down + em * 0.08,
                    stroke * 1.3,
                );
                result.rule(x + em * 0.38, radicand.down, em * 0.30, -height, stroke);
                result.rule(x + em * 0.68, top, radicand.width + em * 0.18, 0.0, stroke);
                result.put(radicand, x + em * 0.78, 0.0);
                Some(result)
            }
            _ => None,
        }
    }

    fn content(self, atom: Content<'_>) -> Option<Layout> {
        let em = self.em;
        let plain = |text: &str| Layout::glyph(text, Face::Math, em, 0.0);
        Some(match atom {
            Content::Number(text) => plain(text),
            Content::Text("&nbsp;") => plain(" "),
            Content::Text(text) if !text.is_empty() && !text.contains(['\\', '\n', '\r']) => {
                plain(text)
            }
            Content::Function(text) if !text.is_empty() => {
                Layout::glyph(text, Face::Math, em, 0.07 * em)
            }
            Content::Ordinary {
                mut content,
                stretchy: false,
            } => {
                let face = match self.font {
                    Some(Font::UpRight) => Face::Math,
                    Some(Font::Italic) => Face::Italic,
                    Some(Font::Bold | Font::BoldSymbol | Font::BoldItalic) => Face::Bold,
                    Some(Font::DoubleStruck) => {
                        content = match content {
                            'C' => 'ℂ',
                            'H' => 'ℍ',
                            'N' => 'ℕ',
                            'P' => 'ℙ',
                            'Q' => 'ℚ',
                            'R' => 'ℝ',
                            'Z' => 'ℤ',
                            'A'..='Z' => char::from_u32(content as u32 - 'A' as u32 + 0x1D538)?,
                            _ => return None,
                        };
                        Face::Math
                    }
                    Some(_) => return None,
                    None if content.is_alphabetic() => Face::Italic,
                    None => Face::Math,
                };
                Layout::glyph(&content.to_string(), face, em, 0.0)
            }
            Content::LargeOp { content, small } => {
                let size = if small {
                    em
                } else if self.display {
                    1.7 * em
                } else {
                    1.15 * em
                };
                Layout::glyph(&content.to_string(), Face::Math, size, 0.0)
            }
            Content::BinaryOp { content, .. } => {
                Layout::glyph(&content.to_string(), Face::Math, em, 0.12 * em)
            }
            Content::Relation { content, .. } => {
                let mut buf = [0u8; 8];
                let symbol = std::str::from_utf8(content.encode_utf8_to_buf(&mut buf)).ok()?;
                Layout::glyph(symbol, Face::Math, em, 0.20 * em)
            }
            Content::Delimiter { content, .. } | Content::Punctuation(content) => {
                plain(&content.to_string())
            }
            _ => return None,
        })
    }

    fn matrix(self, group: Grouping, events: &mut IntoIter<Event<'_>>) -> Option<Layout> {
        use ColumnAlignment::{Center, Left, Right};
        let mut widths = Vec::<f32>::new();
        let mut rows = Vec::new();
        loop {
            let mut row = Vec::new();
            let mut up = self.em * 0.55;
            let mut down = up;
            loop {
                if row.len() == 32 || rows.len() == 32 {
                    return None;
                }
                let cell = self.row(events)?;
                if widths.len() == row.len() {
                    widths.push(0.0);
                }
                widths[row.len()] = widths[row.len()].max(cell.width);
                up = up.max(cell.up);
                down = down.max(cell.down);
                row.push(cell);
                if !matches!(
                    events.as_slice().first(),
                    Some(Event::EnvironmentFlow(EnvironmentFlow::Alignment))
                ) {
                    break;
                }
                events.next();
            }
            rows.push((row, up, down));
            match events.as_slice().first()? {
                Event::End => break,
                Event::EnvironmentFlow(EnvironmentFlow::NewLine {
                    spacing: None,
                    horizontal_lines,
                }) if horizontal_lines.is_empty() => {
                    events.next();
                }
                _ => return None,
            }
        }
        let mut y = -0.5 * rows.iter().map(|(_, up, down)| up + down).sum::<f32>();
        let mut result = Layout::default();
        for (cells, up, down) in rows {
            let mut x = 0.0;
            for (i, cell) in cells.into_iter().enumerate() {
                let alignment =
                    match group {
                        Grouping::Matrix { alignment } => alignment,
                        Grouping::Array(ref spec) if spec.len() == widths.len() => {
                            let ArrayColumn::Column(align) = spec[i] else {
                                return None;
                            };
                            align
                        }
                        Grouping::Cases { .. } => Left,
                        Grouping::Aligned | Grouping::Split | Grouping::Align { .. } => {
                            if i % 2 == 0 { Right } else { Left }
                        }
                        Grouping::Gathered
                        | Grouping::Gather { .. }
                        | Grouping::Equation { .. } => Center,
                        _ => return None,
                    };
                let dx = (widths[i] - cell.width)
                    * match alignment {
                        Left => 0.0,
                        Center => 0.5,
                        Right => 1.0,
                    };
                result.put(cell, x + dx, y + up);
                x += widths[i]
                    + if alignment == Right
                        && matches!(
                            group,
                            Grouping::Aligned | Grouping::Split | Grouping::Align { .. }
                        )
                    {
                        0.0
                    } else {
                        0.7 * self.em
                    };
            }
            y += up + down;
        }
        if let Grouping::Cases { left } = group {
            result = result.delimit(left.then_some('{'), (!left).then_some('}'), self.em);
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Primitive;

    fn center(scene: &Scene, literal: &str) -> (f32, f32) {
        scene
            .items
            .iter()
            .find_map(|item| match item {
                Primitive::Text {
                    text, x, y, w, h, ..
                } if text == literal => Some((x + w * 0.5, y + h * 0.5)),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn example_equations_keep_the_baseline_and_fraction_geometry() {
        let inline = render("E = mc^2", false).unwrap();
        let (cx, cy) = center(&inline, "c");
        let (x, y) = center(&inline, "2");
        assert!(x > cx && y < cy && cy < inline.baseline && inline.baseline < inline.height);

        let integral = render(r"\int_0^1 x^2\,\mathrm{d}x = \frac{1}{3}", true).unwrap();
        let axis = center(&integral, "=").1;
        assert!(center(&integral, "0").1 > axis && center(&integral, "1").1 < axis);
        let (x, y) = center(&integral, "3");
        assert!(y > axis);
        assert!(integral.items.iter().any(|item| matches!(
            item,
            Primitive::Line { x1, x2, y1, y2, .. }
                if *x1 < x && *x2 > x && y1 == y2 && (*y1 - axis).abs() < 0.01
        )));
        assert!(integral.items.iter().any(|item| matches!(
            item,
            Primitive::Text { text, face: Face::Math, .. } if text == "d"
        )));
    }

    #[test]
    fn roots_sums_differentials_and_matrices() {
        let sum = render(r"\sum_{k=1}^n \sqrt[3]{\alpha_k+\beta} \leq \infty", true).unwrap();
        let (_, axis) = center(&sum, "∑");
        assert!(center(&sum, "1").1 > axis && center(&sum, "n").1 < axis);
        assert!(center(&sum, "α").0 < center(&sum, "β").0);
        assert!(
            sum.items
                .iter()
                .filter(|m| matches!(m, Primitive::Line { .. }))
                .count()
                >= 4
        );

        let matrix = render(r"A = \begin{bmatrix}a & b \\ c & d\end{bmatrix}", true).unwrap();
        assert_eq!(center(&matrix, "a").0, center(&matrix, "c").0);
        assert!(center(&matrix, "a").1 < center(&matrix, "c").1);
        assert!(center(&matrix, "b").0 > center(&matrix, "a").0);
        assert!(render(r"\begin{cases}x & x\ge 0 \\ -x & x<0\end{cases}", true).is_some());
        assert!(
            render(
                r"\begin{array}{cc}a&b\\ \overline{c}&\underline{d}\end{array}",
                true
            )
            .is_some()
        );
    }

    #[test]
    fn invalid_or_excessive_tex_stays_readable_as_source() {
        for bad in [
            "",
            r"\frac{1}",
            r"\unknown{x}",
            r"\def\x{x}\x",
            r"\color{red} x",
            "x^",
            "x\0",
        ] {
            assert!(render(bad, false).is_none(), "{bad:?}");
        }
        assert!(render(&r"\sqrt".repeat(256), false).is_none());
        let nested = format!("{}x{}", "{".repeat(48), "}".repeat(48));
        assert!(render(&nested, false).is_none());
        assert!(render(&"a".repeat(4097), false).is_none());
    }
}
