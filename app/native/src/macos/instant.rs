//! Immutable snapshots are retained by the UI while an update is in flight.
//! Publish a new snapshot only after AppKit has checked the live edit version.
use super::{Bytes, DisplayRange};
use crate::{InstantSpan, instant_spans, update_instant_spans};
use std::{ffi::c_void, ops::Range};

struct Snapshot {
    text: String,
    spans: Vec<InstantSpan>,
    units: usize,
}

impl Snapshot {
    // The dirty range comes from NSTextStorage, expanded to complete lines.
    // If a container spans the boundary or syntax changed elsewhere, restyle
    // the whole editor. The same applies when no edit range was observed.
    fn local(&self, previous: &Self, dirty: DisplayRange) -> Option<(Range<usize>, Range<usize>)> {
        let first = dirty.start;
        let end = first.checked_add(dirty.length)?;
        if dirty.length == 0 || end > self.units {
            return None;
        }
        let old_end = previous.units.checked_sub(self.units - end)?;
        if old_end < first {
            return None;
        }
        let inside = |runs: &[InstantSpan], right: usize| {
            let a = runs.partition_point(|r| r.start + r.length <= first);
            let b = runs.partition_point(|r| r.start < right);
            if a > b
                || runs.get(a).is_some_and(|r| r.start < first)
                || (b > 0 && runs[b - 1].start + runs[b - 1].length > right)
            {
                return None;
            }
            Some(a..b)
        };
        let new = inside(&self.spans, end)?;
        let old = inside(&previous.spans, old_end)?;
        if self.spans[..new.start] != previous.spans[..old.start] {
            return None;
        }
        let next_tail = &self.spans[new.end..];
        let old_tail = &previous.spans[old.end..];
        if next_tail.len() != old_tail.len()
            || next_tail.iter().zip(old_tail).any(|(a, b)| {
                a.flags != b.flags || a.length != b.length || a.start - end != b.start - old_end
            })
        {
            return None;
        }
        Some((first..end, new))
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_instant_update(
    previous: Option<&Snapshot>,
    source: Bytes,
    lines: DisplayRange,
    actual: &mut DisplayRange,
    context: *mut c_void,
    emit: extern "C" fn(*mut c_void, usize, usize, u32),
) -> *mut Snapshot {
    let Ok(text) = (unsafe { source.text() }) else {
        return std::ptr::null_mut();
    };
    let spans = match previous {
        Some(old) => update_instant_spans(&old.text, &old.spans, text),
        None => instant_spans(text),
    };
    let current = Snapshot {
        text: text.into(),
        spans,
        units: text.encode_utf16().count(),
    };
    let (region, items) = previous
        .and_then(|prev| current.local(prev, lines))
        .unwrap_or((0..current.units, 0..current.spans.len()));
    *actual = (&region).into();
    for run in &current.spans[items] {
        emit(context, run.start, run.length, run.flags);
    }
    Box::into_raw(Box::new(current))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn jmd_instant_release(snapshot: *mut Snapshot) {
    if !snapshot.is_null() {
        drop(unsafe { Box::from_raw(snapshot) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Snapshot {
        Snapshot {
            text: s.to_string(),
            spans: instant_spans(s),
            units: s.encode_utf16().count(),
        }
    }

    #[test]
    fn accept_shifted_tail_but_reject_remote_syntax_changes() {
        let old = parse("**a**\n\nabc\n\n*tail*");
        let next = parse("**a**\n\n🌊 **b**\n\n*tail*");
        let (region, indices) = next
            .local(
                &old,
                DisplayRange {
                    start: 7,
                    length: 9,
                },
            )
            .unwrap();
        assert_eq!(region, 7..16);
        assert!(
            next.spans[indices]
                .iter()
                .any(|r| r.flags & crate::STRONG != 0)
        );
        let broken = parse("**a**\n\n```\n\n*tail*");
        assert!(
            broken
                .local(
                    &old,
                    DisplayRange {
                        start: 7,
                        length: 4
                    }
                )
                .is_none()
        );
    }
}
