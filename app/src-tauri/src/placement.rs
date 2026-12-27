use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{Manager, Window};
use windows::Win32::{
    Foundation::RECT,
    UI::WindowsAndMessaging::{
        GetWindowPlacement, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, SetWindowPlacement, WINDOWPLACEMENT,
    },
};

#[derive(Serialize, Deserialize)]
struct Placement {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    maximized: bool,
}

fn path(window: &Window) -> Option<PathBuf> {
    Some(window.path().app_local_data_dir().ok()?.join("window.json"))
}

// Keep both calls in Windows workspace coordinates, including on secondary displays.
fn current(window: &Window) -> Option<WINDOWPLACEMENT> {
    let hwnd = window.hwnd().ok()?;
    let mut state = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut state) }.ok()?;
    Some(state)
}

pub fn save(window: &Window) {
    let (Some(file), Some(state)) = (path(window), current(window)) else {
        return;
    };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = state.rcNormalPosition;
    let placement = Placement {
        left,
        top,
        right,
        bottom,
        maximized: state.showCmd == SW_SHOWMAXIMIZED.0 as u32,
    };
    // Preference failures must never prevent closing a document.
    if let Ok(bytes) = serde_json::to_vec(&placement) {
        let _ = fs::create_dir_all(file.parent().unwrap());
        let _ = fs::write(file, bytes);
    }
}

pub fn restore(window: &Window) {
    let Some(bytes) = path(window).and_then(|file| fs::read(file).ok()) else {
        return;
    };
    let Ok(Placement {
        left,
        top,
        right,
        bottom,
        maximized,
    }) = serde_json::from_slice(&bytes)
    else {
        return;
    };
    if right <= left || bottom <= top {
        return;
    }
    if let (Ok(hwnd), Some(mut state)) = (window.hwnd(), current(window)) {
        state.rcNormalPosition = RECT {
            left,
            top,
            right,
            bottom,
        };
        state.showCmd = if maximized {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOWNORMAL
        }
        .0 as u32;
        // Windows adjusts the placement if the previous display is no longer present.
        let _ = unsafe { SetWindowPlacement(hwnd, &state) };
    }
}
