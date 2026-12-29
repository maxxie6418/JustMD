//! Windowed desktop reading. There is exactly one immutable byte snapshot.
//! RichEdit offsets refer to a bounded projection. Cross-window targets,
//! saved locations and search ranges refer to the original UTF-8 bytes.
//! A projection is never a save or export baseline.
use super::*;
use index::Index;
use std::{ops::Range, path::PathBuf, sync::Arc};
mod anchors;
pub(crate) use anchors::TOC_BYTES;
mod code;
mod index;
mod search;
pub use search::SearchFrame;

pub const THRESHOLD: usize = 512 * 1024;
pub const READ_LIMIT: u64 = 128 * 1024 * 1024;

struct Book {
    path: PathBuf,
    target: PathBuf,
    source: LoadedMarkdown,
    revision: u64,
    index: Index,
    properties: Vec<Property>,
}

#[derive(Clone)]
pub struct Page {
    book: Arc<Book>,
    span: Range<usize>,
    prefix: usize,
    safe: Range<usize>,
}

impl Page {
    pub(crate) fn table_start(&self) -> usize {
        self.book.index.blocks[self.book.index.at(self.span.start)].table_start
    }
    pub fn text(&self) -> &str {
        &self.book.source.text
    }
    pub fn characters(&self) -> usize {
        self.book.index.characters
    }
    pub fn selected_characters(&self, range: Range<usize>) -> usize {
        let count = |at: usize| {
            let index = &self.book.index;
            let block = &index.blocks[index.at(at)];
            let end = self
                .text()
                .floor_char_boundary(at.clamp(block.byte, self.text().len()));
            block.characters
                + self.text()[block.byte..end]
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count()
        };
        count(range.end).saturating_sub(count(range.start))
    }
    pub fn same_book(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.book, &other.book)
    }
    pub fn range(&self) -> Range<usize> {
        self.span.clone()
    }
    pub fn blocks(&self) -> usize {
        self.book.index.blocks.len() - 1
    }
    pub fn can_edit(&self) -> bool {
        self.text().len() as u64 + if self.book.source.format.bom { 3 } else { 0 } <= FILE_LIMIT
    }
    pub fn contains(&self, byte: usize) -> bool {
        self.span.contains(&byte) || byte == self.text().len() && byte == self.span.end
    }
    pub fn needs_shift(&self, byte: usize) -> bool {
        !self.safe.contains(&byte) && !(byte == self.text().len() && self.span.end == byte)
    }
    pub fn local(&self, byte: usize) -> usize {
        self.prefix + byte.clamp(self.span.start, self.span.end) - self.span.start
    }
    pub fn absolute(&self, local: usize) -> usize {
        (self.span.start + local.saturating_sub(self.prefix)).min(self.span.end)
    }
    pub fn fraction(&self, byte: usize) -> f64 {
        self.book.index.weight(byte) as f64 / self.book.index.blocks.last().unwrap().weight as f64
    }
    pub fn at_fraction(&self, fraction: f64) -> usize {
        let index = &self.book.index;
        let weight =
            (fraction.clamp(0., 1.) * index.blocks.last().unwrap().weight as f64).round() as usize;
        self.text().floor_char_boundary(index.byte(weight))
    }
    pub fn project(&self, byte: usize, obsidian: bool) -> Result<ReadingDocument, String> {
        self.book.project(byte, obsidian)
    }
    pub fn materialize(&self, obsidian: bool) -> Result<ReadingDocument, String> {
        if !self.can_edit() {
            return Err("超过 16 MiB 的文档使用分段只读预览，可搜索、复制或另存原文。".into());
        }
        let mut doc = ReadingDocument::project(
            &self.book.path,
            &self.book.target,
            LoadedMarkdown {
                text: self.text().to_owned(),
                format: self.book.source.format,
            },
            self.book.revision,
            false,
        )?;
        doc.set_obsidian(obsidian);
        Ok(doc)
    }
    /// Render disjoint source intervals, excluding carried table headers
    /// and fence openers. Never depend on the partial RichEdit selection.
    pub fn rendered_selection(
        &self,
        range: Range<usize>,
        obsidian: bool,
    ) -> Result<String, String> {
        let mut output = String::new();
        let mut cursor = range.start.max(self.book.index.header);
        let limit = range.end.min(self.text().len());
        while cursor < limit {
            let doc = self.project(cursor, obsidian)?;
            let page = doc.page().unwrap();
            let until = page.span.end.min(limit);
            if until <= cursor {
                return Err("文档选区定位失败。".into());
            }
            let start = page.local(cursor);
            let end = page.local(until);
            for span in &doc.spans {
                let r = &span.source;
                if r.start >= end || r.end <= start && r.start < start {
                    continue;
                }
                let shown = doc.span_text(span);
                if span.aligned {
                    if let Some(text) =
                        shown.get(start.saturating_sub(r.start)..end.min(r.end) - r.start)
                    {
                        output.push_str(text);
                    }
                } else {
                    output.push_str(shown);
                }
            }
            cursor = until;
        }
        Ok(output)
    }

    pub fn copy_snapshot(&self, target: &Path) -> Result<(), String> {
        use justmd_core::disk::{SaveBuffer, write_copy};
        if !supports_markdown_path(target) || target == self.book.path {
            return Err("请为副本选择新的 Markdown 文件名。".into());
        }
        let bytes = SaveBuffer::from_markdown(self.text(), self.book.source.format.bom);
        write_copy(target, &bytes).map_err(|e| format!("无法创建副本（{e}）。"))
    }
}

impl Book {
    fn project(self: &Arc<Self>, byte: usize, obsidian: bool) -> Result<ReadingDocument, String> {
        let i = self.index.at(byte);
        let blocks = &self.index.blocks;
        // Keep one block in either scroll direction, plus an extra block
        // after the anchor so Page Down cannot reach a temporary bottom.
        let first = i.saturating_sub(1);
        let last = (i + 3).min(blocks.len() - 1);
        let span = blocks[first].byte..blocks[last].byte;
        let text = &self.source.text;
        let mut fragment = String::new();
        // Include original front matter for table column schema. A leading
        // blank prevents a thematic break mid-document from becoming YAML.
        if self.index.header != 0 {
            fragment.push_str(&text[..self.index.header]);
        } else if first > 0 {
            fragment.push('\n');
        }
        fragment.push_str(&text[blocks[first].lead.clone()]);
        let prefix = fragment.len();
        fragment.push_str(&text[span.clone()]);
        let page = Page {
            book: Arc::clone(self),
            prefix,
            span,
            safe: if first == 0 {
                0
            } else {
                blocks[first + 1].byte
            }..if last == blocks.len() - 1 {
                text.len()
            } else {
                blocks[last - 1].byte
            },
        };
        // The local session handles UTF-16 conversion only. Global anchors
        // must be present on the first projection, including after reflow.
        let (display, spans, elements) =
            projection::with_page(&fragment, self.index.header, &page, obsidian);
        let source_len = fragment.len();
        let session = DocumentSession::from_loaded(
            self.path.clone(),
            &LoadedMarkdown {
                text: fragment,
                format: self.source.format,
            },
        );
        let mut doc = ReadingDocument {
            page: Some(page),
            obsidian,
            attachments: false,
            revision: self.revision,
            properties: self.properties.clone(),
            session,
            display,
            spans,
            elements,
            headings: Vec::new(),
            source_order: Vec::new(),
            source_len,
            root: self.target.parent().ok_or("找不到文件夹。")?.to_owned(),
        };
        doc.index_source();
        Ok(doc)
    }
}

impl ReadingDocument {
    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }
    pub fn full_byte(&self, pos: usize, end: bool) -> Option<usize> {
        let local = if end {
            self.source_end_offset(pos)
        } else {
            self.source_offset(pos)
        }?;
        Some(self.page().map_or(local, |page| page.absolute(local)))
    }
    pub fn local_display(&self, byte: usize) -> Option<usize> {
        self.display_offset(self.page().map_or(byte, |page| page.local(byte)))
    }
    /// The optional early result is read-only and cannot become a tab. The
    /// final result and any subsequent projections use the same disk read.
    pub fn open_windowed(
        path: &Path,
        progressive: bool,
        first: impl FnOnce(Self),
    ) -> Result<Self, String> {
        let mut first = Some(first);
        let (target, bytes, revision) = read_limited(path, READ_LIMIT, |bytes| {
            if !progressive {
                return;
            }
            let text = match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) if e.error_len().is_none() => {
                    std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap()
                }
                Err(_) => return,
            };
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            if let Some(prefix) = opening::stable_prefix(text)
                && let Ok(preview) = Self::project(
                    path,
                    path,
                    justmd_core::storage::markdown_from_text(prefix.into(), false),
                    0,
                    false,
                )
            {
                first.take().unwrap()(preview);
            }
        })?;
        let file = decode_markdown(bytes)?;
        if file.text.len() < THRESHOLD {
            if progressive
                && file.text.len() >= 96 * 1024
                && let Some(first) = first
                && let Some(prefix) = opening::stable_prefix(&file.text)
                && let Ok(doc) = Self::project(
                    path,
                    &target,
                    LoadedMarkdown {
                        text: prefix.into(),
                        format: file.format,
                    },
                    0,
                    false,
                )
            {
                first(doc);
            }
            return Self::project(path, &target, file, revision, false);
        }
        Self::from_snapshot(path, target, file, revision, 0, false)
    }
    pub fn editor_byte(&self, utf16: usize) -> Option<usize> {
        self.session.utf16_to_byte(utf16)
    }
    pub fn use_windowed_preview(&self) -> bool {
        self.page.is_none() && self.source_len >= THRESHOLD
    }
    /// Reuse the live editor snapshot. In particular do not reopen the path,
    /// which may now have been removed, renamed or externally replaced.
    pub fn windowed_preview(&self, byte: usize, revision: u64) -> Result<Self, String> {
        let file = LoadedMarkdown {
            text: self.source(),
            format: self.session.format,
        };
        let target = self
            .root
            .join(self.path().file_name().ok_or("找不到文档名")?);
        Self::from_snapshot(self.path(), target, file, revision, byte, self.obsidian)
    }
    fn from_snapshot(
        path: &Path,
        target: PathBuf,
        file: LoadedMarkdown,
        revision: u64,
        byte: usize,
        obsidian: bool,
    ) -> Result<Self, String> {
        let (index, headings) = Index::build(&file.text);
        let properties = metadata::read(&file.text[..index.header]);
        let book = Arc::new(Book {
            target,
            path: path.to_owned(),
            revision,
            index,
            source: file,
            properties,
        });
        let mut doc = book.project(byte, obsidian)?;
        doc.headings = headings;
        Ok(doc)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod table_tests;
