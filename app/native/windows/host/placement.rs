//! Keep the normal rectangle in Win32 workspace coordinates. SetWindowPlacement
//! corrects an off-screen rectangle after a display is disconnected.
use super::*;
use windows::Win32::System::Registry::*;

const VALUE: windows::core::PCWSTR = w!("WindowPlacementV1");
type Record = [i32; 5];

fn decode([left, top, right, bottom, max]: Record) -> Option<(RECT, bool)> {
    if !(200..=65536).contains(&right.checked_sub(left)?)
        || !(100..=65536).contains(&bottom.checked_sub(top)?)
        || !matches!(max, 0 | 1)
    {
        return None;
    }
    Some((
        RECT {
            left,
            top,
            right,
            bottom,
        },
        max == 1,
    ))
}

fn current(window: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowPlacement(window, &mut placement).ok()?;
    }
    Some(placement)
}

fn record(p: WINDOWPLACEMENT) -> Record {
    let RECT {
        left,
        top,
        right,
        bottom,
    } = p.rcNormalPosition;
    let max = p.showCmd == SW_SHOWMAXIMIZED.0 as u32
        || (p.showCmd == SW_SHOWMINIMIZED.0 as u32 && p.flags.contains(WPF_RESTORETOMAXIMIZED));
    [left, top, right, bottom, max as i32]
}

pub(super) fn save(window: HWND) {
    if cfg!(test) {
        return;
    }
    let Some(p) = current(window) else {
        return;
    };
    let data = record(p);
    if decode(data).is_none() {
        return;
    }
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            registry::KEY,
            VALUE,
            REG_BINARY.0,
            Some(data.as_ptr().cast()),
            size_of::<Record>() as u32,
        );
    }
}

fn load() -> Option<Record> {
    let mut data: Record = [0; 5];
    let mut bytes = size_of::<Record>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            registry::KEY,
            VALUE,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()
        .ok()?;
    }
    (bytes == size_of::<Record>() as u32).then_some(data)
}

pub(crate) fn show(window: HWND) {
    // Reveal the top level only after the home controls or document are ready.
    if !cfg!(test)
        && let Some((rect, max)) = load().and_then(decode)
        && let Some(mut p) = current(window)
    {
        p.rcNormalPosition = rect;
        p.showCmd = if max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }.0 as u32;
        if unsafe { SetWindowPlacement(window, &p) }.is_ok() {
            return;
        }
    }
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_normal_bounds_when_maximized_and_skips_broken_records() {
        let mut p = WINDOWPLACEMENT {
            showCmd: SW_SHOWMAXIMIZED.0 as u32,
            rcNormalPosition: RECT {
                left: -1700,
                top: -400,
                right: -520,
                bottom: 250,
            },
            ..Default::default()
        };
        let (rect, max) = decode(record(p)).unwrap();
        assert!(max && rect.left == -1700 && rect.right == -520);
        p.showCmd = SW_SHOWMINIMIZED.0 as u32;
        p.flags = WPF_RESTORETOMAXIMIZED;
        assert!(decode(record(p)).unwrap().1);
        for bad in [[0; 5], [5, 6, 720, 800, 2], [i32::MIN, 0, i32::MAX, 300, 1]] {
            assert!(decode(bad).is_none());
        }
    }
}
