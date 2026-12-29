//! Cross-window metadata only. Keep source byte addresses, never append
//! definitions to a window (its tail may be a fence, a table or a list).
use super::{index::Block, *};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

pub(crate) const TOC_BYTES: usize = 128 * 1024;
const LABEL_BYTES: usize = 512;
const INDEX_BYTES: usize = 512 * 1024;
const MAX_NAMES: usize = 4096;
const MAX_REFS: usize = 32_768;
// Parse only marked blocks. Even repeated adversarial "[^" markers in a
// 128 MiB file cannot turn the sparse index into a full-document parse.
const SCAN_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Note {
    definition: Option<usize>,
    references: Vec<usize>,
    number: usize,
}

#[derive(Default)]
pub(super) struct Anchors {
    toc: Vec<Heading>,
    links: HashMap<String, (String, String)>,
    notes: HashMap<String, Note>,
    numbered: Vec<String>,
}

impl Anchors {
    pub(super) fn collect(
        &mut self,
        text: &str,
        blocks: &[Block],
        headings: &[Heading],
        toc: bool,
    ) {
        // Never show only the first few headings as if they were the entire
        // outline. Above the cap leave [TOC] literal and use the full sidebar.
        if toc
            && headings.len() <= 2048
            && headings
                .iter()
                .map(|h| h.id.len() + h.title.len() + 24)
                .sum::<usize>()
                <= TOC_BYTES
        {
            self.toc = headings
                .iter()
                .map(|h| Heading {
                    title: h.title.clone(),
                    id: h.id.clone(),
                    level: h.level,
                    source_byte: h.source_byte,
                    source_utf16: h.source_utf16,
                    offset: h.offset,
                })
                .collect();
        }
        let mut scan = SCAN_BYTES;
        let mut bytes = INDEX_BYTES;
        let mut refs = MAX_REFS;
        let mut order = Vec::new();
        for pair in blocks.windows(2) {
            let block = &pair[0];
            if !block.marked {
                continue;
            }
            let body = &text[block.byte..pair[1].byte];
            let Some(left) = scan.checked_sub(body.len() + block.lead.len()) else {
                break;
            };
            scan = left;
            let prefix = block.lead.len();
            let mut fragment = String::with_capacity(body.len() + prefix);
            fragment.push_str(&text[block.lead.clone()]);
            fragment.push_str(body);
            // The legacy footnote flag lets the parser emit references even
            // without a definition in this slice. Only globally paired labels
            // are promoted to links below.
            let parser = Parser::new_ext(
                &fragment,
                projection::markdown_options() | Options::ENABLE_OLD_FOOTNOTES,
            );
            for (label, link) in parser.reference_definitions().iter() {
                if link.span.start < prefix
                    || label.len() > LABEL_BYTES
                    || self.links.len() >= MAX_NAMES
                {
                    continue;
                }
                let name = label.to_lowercase();
                let title = link.title.as_deref().unwrap_or_default();
                let size = name.len() + link.dest.len() + title.len();
                if size > bytes || self.links.contains_key(&name) {
                    continue;
                }
                bytes -= size;
                self.links
                    .insert(name, (link.dest.to_string(), title.to_string()));
            }
            if !body.contains("[^") {
                continue;
            }
            let mut nested = 0usize;
            for (event, range) in parser.into_offset_iter() {
                let (label, definition) = match event {
                    Event::Start(Tag::Image { .. } | Tag::Link { .. }) => {
                        nested += 1;
                        continue;
                    }
                    Event::End(TagEnd::Image | TagEnd::Link) => {
                        nested = nested.saturating_sub(1);
                        continue;
                    }
                    Event::Start(Tag::FootnoteDefinition(label)) => (label, true),
                    Event::FootnoteReference(label) if nested == 0 && refs > 0 => (label, false),
                    _ => continue,
                };
                if label.len() > LABEL_BYTES || range.start < prefix {
                    continue;
                }
                let name = label.to_lowercase();
                if !self.notes.contains_key(&name) {
                    if self.notes.len() >= MAX_NAMES || name.len() * 2 > bytes {
                        continue;
                    }
                    bytes -= name.len() * 2;
                }
                let note = self.notes.entry(name.clone()).or_default();
                let at = block.byte + (range.start - prefix);
                if definition {
                    note.definition.get_or_insert(at);
                } else {
                    if note.references.is_empty() {
                        order.push(name);
                    }
                    note.references.push(at);
                    refs -= 1;
                }
            }
        }
        // Definitions may precede references. An unresolved marker cannot
        // acquire a number or shift the numbers of later valid citations.
        for name in order {
            let note = self.notes.get_mut(&name).unwrap();
            if note.definition.is_some() {
                note.number = self.numbered.len() + 1;
                self.numbered.push(name);
            }
        }
    }

    fn numbered(&self, id: &str) -> Option<&Note> {
        let key = self
            .numbered
            .get(id.parse::<usize>().ok()?.checked_sub(1)?)?;
        self.notes.get(key)
    }
}

impl Page {
    pub(crate) fn toc(&self) -> &[Heading] {
        &self.book.index.anchors.toc
    }
    pub(crate) fn reference(&self, label: &str) -> Option<&(String, String)> {
        if label.len() > LABEL_BYTES {
            return None;
        }
        self.book.index.anchors.links.get(&label.to_lowercase())
    }
    // The parser resolves local definitions before consulting the fallback.
    // If a nearer duplicate shadows an earlier block, first definition wins.
    pub(crate) fn prefer_first_reference<'a>(&'a self, tag: &mut Tag<'a>) {
        if let Tag::Link {
            link_type,
            id,
            dest_url,
            title,
        }
        | Tag::Image {
            link_type,
            id,
            dest_url,
            title,
        } = tag
            && matches!(
                link_type,
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
            )
            && let Some((url, caption)) = self.reference(id)
        {
            *dest_url = url.as_str().into();
            *title = caption.as_str().into();
        }
    }
    pub(crate) fn has_notes(&self) -> bool {
        !self.book.index.anchors.numbered.is_empty()
    }
    fn note(&self, label: &str) -> Option<&Note> {
        if label.len() > LABEL_BYTES {
            return None;
        }
        self.book
            .index
            .anchors
            .notes
            .get(&label.to_lowercase())
            .filter(|note| note.number != 0)
    }
    pub(crate) fn definition(&self, label: &str, local: usize) -> Option<(usize, usize)> {
        let note = self.note(label)?;
        (local >= self.prefix && note.definition == Some(self.absolute(local)))
            .then_some((note.number, note.references.len()))
    }
    pub(crate) fn citation(&self, label: &str, local: usize) -> Option<(usize, usize)> {
        if local < self.prefix {
            return None;
        }
        let note = self.note(label)?;
        let n = note.references.binary_search(&self.absolute(local)).ok()?;
        Some((note.number, n + 1))
    }

    /// Global UTF-8 target for the same note and backlink IDs emitted by
    /// full-document projection. These can be outside the resident viewport.
    pub fn note_target(&self, href: &str) -> Option<usize> {
        let anchors = &self.book.index.anchors;
        if let Some(id) = href.strip_prefix("#^note-") {
            return anchors.numbered(id)?.definition;
        }
        let (id, n) = href.strip_prefix("#^back-")?.split_once('-')?;
        anchors
            .numbered(id)?
            .references
            .get(n.parse::<usize>().ok()?.checked_sub(1)?)
            .copied()
    }
}
