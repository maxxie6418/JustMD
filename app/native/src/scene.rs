//! Device-independent primitives in logical points. The origin is top-left.
//! Hosts draw these using the active document palette and system fonts.
#[derive(Clone, Debug)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    pub items: Vec<Primitive>,
}

#[derive(Clone, Debug)]
pub enum Primitive {
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        stroke: f32,
        ink: Ink,
        dashed: bool,
    },
    Shape {
        shape: Shape,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        stroke: f32,
        outline: Ink,
        fill: Ink,
    },
    Text {
        text: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        face: Face,
        ink: Ink,
    },
}

// These discriminants cross the AppKit boundary. Keep in sync with Core.h.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ink {
    Text,
    Muted,
    Accent,
    Border,
    Paper,
    Panel,
    Tint,
    Clear,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Face {
    Regular,
    Bold,
    Math,
    Italic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Shape {
    Rect,
    Round,
    Capsule,
    Ellipse,
    Diamond,
}

#[allow(clippy::too_many_arguments)]
impl Scene {
    pub fn new(width: f32, height: f32, baseline: f32) -> Self {
        Self {
            width,
            height,
            baseline,
            items: Vec::new(),
        }
    }

    pub fn line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        stroke: f32,
        ink: Ink,
        dashed: bool,
    ) {
        self.items.push(Primitive::Line {
            x1,
            y1,
            x2,
            y2,
            stroke,
            ink,
            dashed,
        });
    }

    pub fn shape(
        &mut self,
        shape: Shape,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        stroke: f32,
        outline: Ink,
        fill: Ink,
    ) {
        self.items.push(Primitive::Shape {
            shape,
            x,
            y,
            w,
            h,
            stroke,
            outline,
            fill,
        });
    }

    pub fn text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        face: Face,
        ink: Ink,
    ) {
        self.items.push(Primitive::Text {
            text: text.into(),
            x,
            y,
            w,
            h,
            size,
            face,
            ink,
        });
    }
}

/// Stop expensive layout independently of the input file limit. A failed
/// attempt counts too. The remaining source stays selectable in the reader.
#[derive(Default)]
pub(crate) struct Budget {
    attempts: usize,
    input: usize,
    primitives: usize,
}

impl Budget {
    pub fn render(&mut self, source: &str, kind: crate::FigureKind) -> Option<Scene> {
        use crate::FigureKind;
        if self.attempts >= 1024
            || self.input + source.len() > 256 * 1024
            || source.len() > 16 * 1024
        {
            return None;
        }
        self.attempts += 1;
        self.input += source.len();
        let scene = match kind {
            FigureKind::Mermaid => crate::mermaid::render(source)?,
            _ => crate::formula::render(source.trim(), kind == FigureKind::Display)?,
        };
        self.primitives += scene.items.len();
        (self.primitives <= 32_768
            && !scene.items.is_empty()
            && (1.0..=4096.0).contains(&scene.width)
            && (1.0..=4096.0).contains(&scene.height)
            && (0.0..=scene.height).contains(&scene.baseline))
        .then_some(scene)
    }
}
