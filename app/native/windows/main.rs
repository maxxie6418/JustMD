#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod find;
#[cfg(windows)]
mod home;
#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod markdown;
#[cfg(any(windows, test))]
mod offsets;
#[cfg(any(windows, test))]
mod preferences;
#[cfg(any(windows, test))]
mod recent;
#[cfg(windows)]
mod text;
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
