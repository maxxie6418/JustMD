//! RichEdit is the authority for case, word boundaries and UTF-16 positions.
//! Count matches in short batches so a frequent term cannot starve input.
#[path = "find_large.rs"]
mod large;
use crate::{offsets::Matches, text::View};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use windows::Win32::UI::Controls::Dialogs::*;

#[derive(Default)]
pub struct Find {
    pub visible: bool,
    pub flags: FINDREPLACE_FLAGS,
    term: Vec<u16>,
    original: Range<usize>,
    matches: Matches,
    long: Option<large::Scan>,
    origin: Option<Range<usize>>,
    index: usize,
    scanning: bool,
    deferred: isize,
}

impl Find {
    pub fn open(&mut self, view: &View, term: Vec<u16>) {
        self.original = view.selection();
        self.origin = view.search_origin.take();
        self.visible = true;
        self.reset(view, term);
    }

    pub fn close(&mut self, view: &View) {
        self.visible = false;
        self.reset(view, Vec::new());
    }

    pub fn has_term(&self, term: &[u16]) -> bool {
        self.term == term
    }

    pub fn navigable(&self) -> bool {
        self.count() != 0 || self.scanning
    }

    pub fn reset(&mut self, view: &View, term: Vec<u16>) {
        if self.count() != 0 {
            if let Some(range) = &self.origin {
                view.pending_hit.set(Some(range.clone()));
            } else {
                view.set_selection(self.original.clone());
            }
        }
        self.long = view
            .page
            .as_ref()
            .and_then(|page| large::Scan::start(page.clone(), &term, self.flags, view.obsidian));
        // Release the previous search's checkpoints on close or query change.
        self.matches = Matches::default();
        self.index = 0;
        self.deferred = 0;
        self.scanning = term.len() > 1 && (view.page.is_none() || self.long.is_some());
        self.term = term;
    }

    pub fn advance(&mut self, view: &View, down: bool) {
        let delta = if down { 1 } else { -1 };
        self.deferred += delta;
        self.navigate(view);
    }

    fn count(&self) -> usize {
        self.long
            .as_ref()
            .map_or(self.matches.count, |long| long.count)
    }
    fn navigate(&mut self, view: &View) {
        let target = self.index as isize + self.deferred;
        let count = self.count() as isize;
        // Wait for the total only when wrapping backwards or beyond the
        // scanned prefix. Forward navigation resumes as hits arrive.
        if count == 0 || self.scanning && !(0..count).contains(&target) {
            return;
        }
        let index = target.rem_euclid(count) as usize;
        self.deferred = 0;
        if let Some(scan) = &self.long {
            if let Some(hit) = scan.locate(index) {
                self.index = index;
                view.pending_hit.set(Some(hit));
            }
            return;
        }
        if let Some(hit) = self
            .matches
            .locate(index, |from| view.find_after(&self.term, self.flags, from))
        {
            self.index = index;
            view.select_match(hit);
        }
    }

    pub fn scan(&mut self, view: &View) -> bool {
        let started = Instant::now();
        if self.scanning
            && let Some(scan) = &mut self.long
        {
            self.scanning = scan.poll(view);
        }
        while self.long.is_none() && self.scanning && started.elapsed() < Duration::from_millis(6) {
            if let Some(found) = view.find_after(&self.term, self.flags, self.matches.resume) {
                self.matches.push(&found);
                if self.matches.count == 1 {
                    view.select_match(found);
                }
            } else {
                self.scanning = false;
            }
        }
        if self.deferred != 0 {
            self.navigate(view);
        }
        self.scanning
    }

    pub fn label(&self) -> String {
        if self.term.len() < 2 {
            return String::new();
        }
        let n = self.count();
        let progress = if self.scanning { "+" } else { "" };
        format!("{} / {n}{progress}", self.index + usize::from(n > 0))
    }
}
