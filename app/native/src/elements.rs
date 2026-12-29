//! Ranges refer to UTF-16 units in the shared reading text, before native
//! rendering. Hosts must keep the number of units intact when styling cells
//! and replacing attachment placeholders.

use std::ops::Range;

#[derive(Debug, Default)]
pub struct Elements {
    pub(crate) notes: std::collections::HashMap<String, usize>,
    pub tables: Vec<Table>,
    pub links: Vec<Link>,
    pub images: Vec<Image>,
    pub code_blocks: Vec<CodeBlock>,
    pub figures: Vec<Figure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FigureKind {
    Inline,
    Display,
    Mermaid,
}

#[derive(Debug)]
pub struct Figure {
    pub range: Range<usize>,
    pub kind: FigureKind,
    pub scene: crate::Scene,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ColumnKind {
    #[default]
    Text,
    Single,
    Multi,
    Date,
    Url,
}

#[derive(Debug)]
pub struct Table {
    pub range: Range<usize>,
    pub columns: usize,
    /// One per column: 0 left or default, 1 center, 2 right.
    pub alignments: Vec<u8>,
    pub kinds: Vec<ColumnKind>,
    /// Preferred column widths in points, or zero for automatic sizing.
    pub widths: Vec<u16>,
    /// Header first, then body in row-major order. Each range includes its
    /// terminating separator: a tab or the final LF of that row.
    pub cells: Vec<Range<usize>>,
}

#[derive(Debug)]
pub struct Link {
    pub range: Range<usize>,
    pub target: String,
    pub title: String,
}

#[derive(Debug)]
pub struct Image {
    /// Includes the U+FFFC attachment marker followed by the visible alt text.
    pub range: Range<usize>,
    pub target: String,
    pub title: String,
    pub alt: String,
}

#[derive(Debug)]
pub struct CodeBlock {
    /// Includes a final LF, even when the source ended without one.
    pub range: Range<usize>,
    pub language: String,
    /// Literal content, without fences or synthetic display line breaks.
    pub text: String,
}
