//! Generated from the same seven groups as the desktop editor. Persist
//! characters rather than indices so a reordered catalog preserves history.
use super::*;
use windows::Win32::System::Registry::*;

pub(super) type Entry = (&'static str, &'static str);
const RECENT: windows::core::PCWSTR = w!("RecentEmoji");
const LIMIT: usize = 24;

pub(super) struct Group {
    pub icon: &'static str,
    pub title: &'static str,
    pub entries: Vec<Entry>,
}

fn stored() -> Vec<u16> {
    if cfg!(test) {
        return vec![];
    }
    let mut data = vec![0u16; LIMIT * 25 + 1];
    let mut size = (data.len() * 2) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            registry::KEY,
            RECENT,
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if found.is_err() {
        return vec![];
    }
    data.truncate(size as usize / 2);
    data
}

fn history(catalog: &[Group], raw: &[u16]) -> Vec<Entry> {
    let mut list = vec![];
    for v in raw.split(|c| *c == 0).take(LIMIT) {
        if v.is_empty() {
            break;
        }
        if let Some(&entry) = catalog
            .iter()
            .skip(1)
            .flat_map(|group| &group.entries)
            .find(|entry| entry.0.encode_utf16().eq(v.iter().copied()))
            && !list.contains(&entry)
        {
            list.push(entry);
        }
    }
    list
}

pub(super) fn catalog() -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    for line in include_str!("../../../../assets/emoji.tsv").lines() {
        let (value, title) = line.split_once('\t').expect("generated catalog");
        if value.starts_with("emoji-") {
            groups.push(Group {
                icon: value,
                title,
                entries: vec![],
            });
        } else if let Some(group) = groups.last_mut() {
            group.entries.push((value, title));
        }
    }
    groups[0].entries = history(&groups, &stored());
    groups
}

fn pack(recent: &[Entry], selected: Entry) -> Vec<u16> {
    std::iter::once(&selected)
        .chain(recent.iter().filter(|entry| **entry != selected))
        .take(LIMIT)
        .flat_map(|entry| entry.0.encode_utf16().chain([0]))
        .chain([0])
        .collect()
}

pub(super) fn remember(recent: &[Entry], selected: Entry) {
    if !cfg!(test) {
        let data = pack(recent, selected);
        unsafe {
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                registry::KEY,
                RECENT,
                REG_MULTI_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            );
        }
    }
}

#[test]
fn catalog_and_history_match_the_desktop_source() {
    let groups = catalog();
    assert_eq!(groups.len(), 8);
    assert!(groups[0].entries.is_empty());
    assert!(groups[1..].iter().all(|g| g.entries.len() == 16));
    let mut entries = vec![];
    for &entry in groups.iter().flat_map(|g| &g.entries) {
        entries = history(&groups, &pack(&entries, entry));
        assert_eq!(entries.first(), Some(&entry));
    }
    assert_eq!(entries.len(), LIMIT);
    let again = entries[11];
    let packed = pack(&entries, again);
    assert!(packed.ends_with(&[0, 0]));
    entries = history(&groups, &packed);
    assert_eq!(entries[0], again);
    assert_eq!(entries.iter().filter(|e| **e == again).count(), 1);
    assert!(history(&groups, &[0xd800, 0, 0]).is_empty());
}
