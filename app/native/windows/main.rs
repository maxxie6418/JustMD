#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod dock;
#[cfg(any(windows, test))]
mod editing;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod external;
#[cfg(windows)]
mod find;
#[cfg(windows)]
mod home;
#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod instant;
#[cfg(any(windows, test))]
mod markdown;
#[cfg(any(windows, test))]
mod offsets;
#[cfg(windows)]
mod pictures;
#[cfg(any(windows, test))]
mod preferences;
#[cfg(any(windows, test))]
mod recent;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod safety;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod toolbar;
#[cfg(windows)]
mod viewer;

#[cfg(windows)]
fn main() {
    if let Err(error) = host::run() {
        host::alert(None, &error.to_string());
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("JustMD Native for Windows requires Windows.");
}
