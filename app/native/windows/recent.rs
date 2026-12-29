//! A short path list shared by preview windows. Opening the menu or home
//! screen never reads, canonicalizes or probes any of these files.
use justmd_core::storage::supports_markdown_path;
use std::path::{Path, PathBuf};

// Normal dialog paths and verbatim paths returned by canonicalized links
// identify the same local file. No file-system access during tab switches.
pub fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let (Some(a), Some(b)) = (a.to_str(), b.to_str()) else {
        return false;
    };
    a.trim_start_matches(r"\\?\")
        .eq_ignore_ascii_case(b.trim_start_matches(r"\\?\"))
}

// Ctrl+Tab from home resumes the last visible tab before starting a cycle.
pub fn cycle_tab(count: usize, current: usize, home: bool, back: bool) -> Option<usize> {
    if current >= count {
        return None;
    }
    if home {
        return Some(current);
    }
    Some(if back {
        current.checked_sub(1).unwrap_or(count - 1)
    } else {
        (current + 1) % count
    })
}

pub const LIMIT: usize = 5;

#[derive(Default)]
pub struct Recent {
    pub paths: Vec<PathBuf>,
    pub hidden: bool,
}

impl Recent {
    fn remember(&mut self, path: PathBuf) {
        if !path.is_absolute() || !supports_markdown_path(&path) {
            return;
        }
        self.paths.retain(|existing| !same_path(existing, &path));
        self.paths.insert(0, path);
        self.paths.truncate(LIMIT);
    }

    pub fn label(&self, path: &Path) -> String {
        let name = path.file_name();
        if self.paths.iter().filter(|p| p.file_name() == name).count() > 1 {
            return path.to_string_lossy().into_owned();
        }
        name.unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn toggle(&mut self) {
        self.hidden = !self.hidden;
    }
}

#[cfg(windows)]
mod storage {
    use super::*;
    use crate::preferences::registry::{KEY, read};
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
    };
    use windows::{
        Win32::System::Registry::*,
        core::{PCWSTR, w},
    };

    const PATHS: PCWSTR = w!("RecentMarkdown");
    const MAX_BYTES: u32 = 2 * (LIMIT as u32 * 32768 + 1);

    fn stored_paths() -> Option<Vec<u16>> {
        if cfg!(test) {
            return None;
        }
        let mut size = 0;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                PATHS,
                RRF_RT_REG_MULTI_SZ,
                None,
                None,
                Some(&mut size),
            )
            .ok()
            .ok()?;
            if size == 0 || size > MAX_BYTES || size % 2 != 0 {
                return None;
            }
            let mut data = vec![0u16; size as usize / 2];
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                PATHS,
                RRF_RT_REG_MULTI_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
            Some(data)
        }
    }

    impl Recent {
        pub fn load() -> Self {
            let mut recent = Self {
                hidden: read(KEY, w!("HideRecent")) == Some(1),
                ..Default::default()
            };
            if let Some(paths) = stored_paths() {
                for entry in paths
                    .split(|&n| n == 0)
                    .rev()
                    .filter(|s| !s.is_empty())
                    .take(LIMIT)
                {
                    recent.remember(OsString::from_wide(entry).into());
                }
            }
            recent
        }

        pub fn opened(&mut self, path: &Path) {
            if cfg!(test) {
                self.remember(path.to_owned());
                return;
            }
            // Another window may have opened a file since this one started.
            if let Ok(path) = std::path::absolute(path) {
                *self = Self::load();
                self.remember(path);
                let mut data = Vec::new();
                for path in &self.paths {
                    data.extend(path.as_os_str().encode_wide());
                    data.push(0);
                }
                data.push(0);
                unsafe {
                    let _ = RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        KEY,
                        PATHS,
                        REG_MULTI_SZ.0,
                        Some(data.as_ptr().cast()),
                        (data.len() * 2) as u32,
                    );
                }
            }
        }

        pub fn clear(&mut self) {
            self.paths.clear();
            if cfg!(test) {
                return;
            }
            unsafe {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, PATHS);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returning_from_home_resumes_before_cycling_in_either_direction() {
        assert_eq!(cycle_tab(0, 0, true, false), None);
        assert_eq!(cycle_tab(1, 0, false, true), Some(0));
        assert_eq!(cycle_tab(3, 1, true, false), Some(1));
        assert_eq!(cycle_tab(3, 1, false, false), Some(2));
        assert_eq!(cycle_tab(3, 2, false, false), Some(0));
        assert_eq!(cycle_tab(3, 0, false, true), Some(2));
    }

    #[test]
    fn regular_and_verbatim_paths_share_an_open_tab() {
        assert!(same_path(
            Path::new(r"C:\目录\Name.md"),
            Path::new(r"\\?\C:\目录\name.md")
        ));
        assert!(!same_path(
            Path::new(r"C:\目录\Name.md"),
            Path::new(r"D:\目录\name.md")
        ));
    }

    #[test]
    fn newest_first_without_file_io_and_hidden_history_is_preserved() {
        let root = std::env::current_dir().unwrap();
        let mut recent = Recent::default();
        for file in [
            "0.md",
            "1.md",
            "2.md",
            "3.md",
            "4.md",
            "测试.MARKDOWN",
            "binary.exe",
            "3.md",
        ] {
            recent.remember(root.join(file));
        }
        recent.remember(PathBuf::from("relative.md"));
        assert_eq!(recent.paths.len(), LIMIT);
        assert_eq!(recent.paths[0], root.join("3.md"));
        assert_eq!(recent.label(&recent.paths[1]), "测试.MARKDOWN");
        assert_eq!(recent.paths[4], root.join("1.md"));
        recent.remember(root.join("other").join("3.md"));
        assert_ne!(
            recent.label(&recent.paths[0]),
            recent.label(&recent.paths[1])
        );
        recent.toggle();
        assert!(recent.hidden && recent.paths.len() == LIMIT);
    }
}
