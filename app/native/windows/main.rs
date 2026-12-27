#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod offsets;
#[cfg(windows)]
mod text;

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
