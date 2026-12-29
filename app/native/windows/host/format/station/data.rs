//! In-process transfer for machines that cannot create a window station.
//! IRichEditOle::GetClipboardData produces an IDataObject for an explicit
//! range. It is never published to OLE or the desktop clipboard.
use super::super::context::{CLIP_COPY, CUT, PASTE};
use super::*;
use std::cell::RefCell;
use windows::Win32::{
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{CF_UNICODETEXT, ReleaseStgMedium},
    },
    UI::Controls::{
        EM_REPLACESEL,
        RichEdit::{CHARRANGE, EM_GETOLEINTERFACE, IRichEditOle},
    },
};

thread_local! {
    static OBJECT:RefCell<Option<IDataObject>>=const{RefCell::new(None)};
}

pub(super) struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        // Release the control's object before its window and OLE apartment.
        OBJECT.take();
    }
}

pub(in crate::host::format) fn available() -> bool {
    OBJECT.with_borrow(Option::is_some)
}

pub(super) fn read() -> Result<String> {
    let object = OBJECT.with_borrow(Clone::clone).ok_or_else(denied)?;
    let format = FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    unsafe {
        let mut medium = object.GetData(&format)?;
        let result = (|| {
            if medium.tymed != format.tymed {
                return Err(denied());
            }
            let memory = medium.u.hGlobal;
            let size = GlobalSize(memory) / size_of::<u16>();
            if !(1..=65536).contains(&size) {
                return Err(denied());
            }
            let ptr = GlobalLock(memory).cast::<u16>();
            if ptr.is_null() {
                return Err(Error::from_thread());
            }
            let units = std::slice::from_raw_parts(ptr, size);
            let text = units
                .iter()
                .position(|&u| u == 0)
                .and_then(|n| String::from_utf16(&units[..n]).ok());
            let _ = GlobalUnlock(memory);
            text.ok_or_else(denied)
        })();
        ReleaseStgMedium(&mut medium);
        result
    }
}

pub(in crate::host::format) fn transfer(view: &text::View, command: u16) -> Result<()> {
    verify()?;
    if !local() || view.composing() || !view.editable && command != CLIP_COPY {
        return Err(denied());
    }
    let edit = view.handle();
    let text = match command {
        CUT | CLIP_COPY => {
            const RECO_COPY: u32 = 2;
            const RECO_CUT: u32 = 3;
            let range = view.selection();
            let mut chars = CHARRANGE {
                cpMin: range.start as i32,
                cpMax: range.end as i32,
            };
            let mut control: Option<IRichEditOle> = None;
            let mut object = None;
            unsafe {
                SendMessageW(
                    edit,
                    EM_GETOLEINTERFACE,
                    None,
                    Some(LPARAM((&raw mut control) as isize)),
                );
                control.ok_or_else(denied)?.GetClipboardData(
                    &mut chars,
                    if command == CUT { RECO_CUT } else { RECO_COPY },
                    &mut object,
                )?;
            }
            OBJECT.set(object);
            // Make sure Unicode text is available before removing a selection.
            if read()?.is_empty() {
                return Err(denied());
            }
            if command == CLIP_COPY {
                return Ok(());
            }
            String::new()
        }
        PASTE => read()?,
        _ => return Err(denied()),
    };
    // Like a plain-text paste, replace the native selection in a single
    // undoable transaction. WM_PASTE would access the interactive clipboard.
    view.boundary();
    unsafe {
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(HSTRING::from(text).as_ptr() as isize)),
        );
    }
    view.boundary();
    Ok(())
}
