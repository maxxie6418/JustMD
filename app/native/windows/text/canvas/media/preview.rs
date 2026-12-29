//! Reserve the natural size in the story, but keep pixels only for images
//! intersecting the viewport. The metadata pass never calls CopyPixels.
use super::*;
use windows::Win32::{Graphics::Imaging::*, System::Com::*};

pub(super) fn factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

pub(super) struct PreviewImage {
    pub size: (f32, f32),
    pub visible: Cell<bool>,
    target: String,
    cost: u64,
    decoded: RefCell<Option<Decoded>>,
}

impl PreviewImage {
    pub fn probe(
        factory: &IWICImagingFactory,
        root: &ImageResolver,
        target: &str,
    ) -> Option<Rc<Self>> {
        let path = root.resolve(target).ok()?;
        let length = path.metadata().ok()?.len();
        let (mut w, mut h) = (0, 0);
        unsafe {
            let decoder = factory
                .CreateDecoderFromFilename(
                    &HSTRING::from(path.as_os_str()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .ok()?;
            decoder.GetFrame(0).ok()?.GetSize(&mut w, &mut h).ok()?;
        }
        if w == 0 || h == 0 || w > 32_768 || h > 32_768 {
            return None;
        }
        let cost = length + u64::from(w) * u64::from(h) * 4;
        if cost > IMAGE_BUDGET {
            return None;
        }
        Some(Rc::new(Self {
            size: (w as f32, h as f32),
            visible: Cell::new(false),
            target: target.to_owned(),
            cost,
            decoded: RefCell::new(None),
        }))
    }

    pub fn retain_visible(&self, budget: &mut u64) {
        if !self.visible.replace(false) {
            self.decoded.take();
        } else if let Some(entry) = self.decoded.borrow().as_ref() {
            *budget = budget.saturating_sub(entry.cost);
        }
    }

    pub fn pixels(&self, objects: &Objects, budget: &mut u64) -> Option<Rc<pictures::Picture>> {
        if let Some(entry) = self.decoded.borrow().as_ref() {
            return entry.picture.clone();
        }
        if self.cost > *budget {
            return None;
        }
        // Resolve again after scrolling. A relative path may have changed
        // while its image was not resident.
        let before = *budget;
        let picture = objects
            .resolver
            .as_ref()?
            .resolve(&self.target)
            .ok()
            .and_then(|path| pictures::load(&path, budget, objects.background))
            .map(Rc::new);
        let cost = if picture.is_some() {
            before - *budget
        } else {
            0
        };
        *budget = before - cost;
        self.decoded.replace(Some(Decoded {
            picture: picture.clone(),
            cost,
        }));
        picture
    }
}

pub(super) fn fallback(dc: HDC, mut rect: RECT, p: Palette, alt: &str) {
    let mut label: Vec<_> = if alt.is_empty() { "图片" } else { alt }
        .encode_utf16()
        .collect();
    unsafe {
        let state = SaveDC(dc);
        SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        SetTextColor(dc, bgr(p.secondary));
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut label,
            &mut rect,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let _ = RestoreDC(dc, state);
    }
}

#[cfg(test)]
impl View {
    pub(crate) fn object_release_probe(&self) -> impl Fn() + use<> {
        let canvas = Rc::downgrade(&view(self.handle()).unwrap());
        let rules = Rc::downgrade(&self.rules);
        move || {
            assert!(canvas.upgrade().is_none(), "retired canvas still attached");
            assert!(
                rules.upgrade().is_none(),
                "retired table layout still attached"
            );
        }
    }

    pub(crate) fn preview_pixels(&self) -> Vec<(String, std::rc::Weak<pictures::Picture>)> {
        let data = view(self.handle()).unwrap();
        data.media
            .borrow()
            .preview
            .iter()
            .filter_map(|image| {
                let entry = image.decoded.borrow();
                let pixels = entry.as_ref()?.picture.as_ref()?;
                Some((image.target.clone(), Rc::downgrade(pixels)))
            })
            .collect()
    }
}
