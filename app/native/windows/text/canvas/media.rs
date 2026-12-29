//! Give native objects space in the original UTF-16 story. This avoids
//! inserting OLE data or replacing source characters with fake text.
use super::*;
use crate::{pictures, viewer};
use justmd_native::{FigureKind, ImageResolver, Scene};
mod preview;
use preview::PreviewImage;

const IMAGE_BUDGET: u64 = 32 * 1024 * 1024;
#[derive(Clone)]
struct Decoded {
    picture: Option<Rc<pictures::Picture>>,
    cost: u64,
}
enum Object {
    Picture(Rc<pictures::Picture>),
    Preview(Rc<PreviewImage>, String),
    Vector(Scene),
}
struct Item {
    at: Range<usize>,
    inline: bool,
    diagram: bool,
    object: Object,
    bounds: Cell<RECT>,
    line_height: Cell<f32>,
}
impl Item {
    fn dimensions(&self, width: f32) -> (f32, f32, f32) {
        let (w, h) = match &self.object {
            Object::Vector(scene) => (scene.width, scene.height),
            Object::Picture(p) => (p.width as f32, p.height as f32),
            Object::Preview(image, _) => image.size,
        };
        let max_h = if self.inline {
            self.line_height.get().min(24.)
        } else {
            480.
        };
        let scale = (width / w)
            .min(max_h / h)
            .min(if self.inline { 0.86 } else { 1. });
        (w * scale, h * scale, scale)
    }
}
pub(super) struct Objects {
    items: Vec<Item>,
    preview: Vec<Rc<PreviewImage>>,
    resolver: Option<ImageResolver>,
    background: u32,
    cache: HashMap<String, Decoded>,
    budget: u64,
    width: Cell<i32>,
    ready: Cell<bool>,
}
impl Objects {
    fn empty(resolver: Option<ImageResolver>, background: u32) -> Self {
        Self {
            items: vec![],
            preview: vec![],
            resolver,
            background,
            cache: HashMap::new(),
            budget: IMAGE_BUDGET,
            width: Cell::new(0),
            ready: Cell::new(false),
        }
    }
    // The active paragraph temporarily exposes the source. Keep its decoded
    // pixels in this document's budget so returning the caret does not read
    // the file again. A new root or background starts a fresh cache.
    fn picture(
        &mut self,
        target: &str,
        previous: Option<&Self>,
        visible: bool,
    ) -> Option<Rc<pictures::Picture>> {
        let root = self.resolver.as_ref()?;
        if let Some(entry) = self.cache.get(target) {
            return entry.picture.clone();
        }
        let decoded = if let Some(old) = previous
            .filter(|p| p.background == self.background)
            .and_then(|p| p.cache.get(target))
        {
            self.budget = self.budget.checked_sub(old.cost)?;
            old.clone()
        } else {
            if !visible || self.budget == 0 {
                return None;
            }
            let before = self.budget;
            let picture = root
                .resolve(target)
                .ok()
                .and_then(|path| pictures::load(&path, &mut self.budget, self.background))
                .map(Rc::new);
            Decoded {
                picture,
                cost: before - self.budget,
            }
        };
        let result = decoded.picture.clone();
        self.cache.insert(target.to_owned(), decoded);
        result
    }
    pub(super) fn new(doc: &ReadingDocument, source: bool, palette: Palette) -> Self {
        let mut out = Self::empty(doc.image_resolver(), palette.background);
        if !source && (!doc.elements.figures.is_empty() || !doc.elements.images.is_empty()) {
            let text: Vec<_> = doc.display.encode_utf16().collect();
            let in_table = |pos| {
                let tables = &doc.elements.tables;
                let i = tables.partition_point(|t| t.range.end <= pos);
                tables.get(i).is_some_and(|t| t.range.contains(&pos))
            };
            let block = |range: &Range<usize>| {
                (range.start == 0 || text[range.start - 1] == 10)
                    && (range.end == text.len()
                        || text[range.end - 1] == 10
                        || text[range.end] == 10)
            };
            for f in &doc.elements.figures {
                if f.range.is_empty() || in_table(f.range.start) {
                    continue;
                }
                let mut at = f.range.clone();
                if text[at.end - 1] == 10 {
                    at.end -= 1;
                }
                if !at.is_empty() && (f.kind == FigureKind::Inline || block(&at)) {
                    out.items.push(Item {
                        at,
                        inline: f.kind == FigureKind::Inline,
                        diagram: f.kind == FigureKind::Mermaid,
                        object: Object::Vector(f.scene.clone()),
                        bounds: Cell::default(),
                        line_height: Cell::default(),
                    });
                }
            }
            let mut references = HashMap::new();
            let factory = (!doc.elements.images.is_empty())
                .then(preview::factory)
                .flatten();
            for image in &doc.elements.images {
                if image.range.is_empty()
                    || in_table(image.range.start)
                    || text[image.range.clone()].contains(&10)
                {
                    continue;
                }
                let picture = references.entry(&image.target).or_insert_with(|| {
                    let picture = PreviewImage::probe(
                        factory.as_ref()?,
                        out.resolver.as_ref()?,
                        &image.target,
                    )?;
                    out.preview.push(picture.clone());
                    Some(picture)
                });
                if let Some(picture) = picture {
                    out.items.push(Item {
                        at: image.range.clone(),
                        inline: !block(&image.range),
                        diagram: false,
                        object: Object::Preview(picture.clone(), image.alt.clone()),
                        bounds: Cell::default(),
                        line_height: Cell::default(),
                    });
                }
            }
            out.items.sort_by_key(|i| i.at.start);
        }
        out
    }
    pub(super) fn instant(
        &self,
        model: Option<&crate::instant::Overlay>,
        palette: Palette,
    ) -> Self {
        let mut out = Self::empty(self.resolver.clone(), palette.background);
        let Some(model) = model else { return out };
        let visible =
            |at: &Range<usize>| at.end <= model.active.start || at.start >= model.active.end;
        out.items = model
            .figures
            .iter()
            .filter(|f| visible(&f.range))
            .map(|f| Item {
                at: f.range.clone(),
                inline: f.kind == FigureKind::Inline,
                diagram: f.kind == FigureKind::Mermaid,
                object: Object::Vector(f.scene.clone()),
                bounds: Cell::default(),
                line_height: Cell::default(),
            })
            .collect();
        for image in &model.images {
            let show = visible(&image.range);
            if let Some(picture) = out.picture(&image.target, Some(self), show)
                && show
            {
                out.items.push(Item {
                    at: image.range.clone(),
                    inline: image.inline,
                    diagram: false,
                    object: Object::Picture(picture),
                    bounds: Cell::default(),
                    line_height: Cell::default(),
                });
            }
        }
        out.items.sort_by_key(|item| item.at.start);
        out
    }
    pub(super) fn layout(&self, edit: HWND, size: u32) {
        if self.items.is_empty() {
            return;
        }
        let col = column(edit);
        let width = ((col.right - col.left) * 96 * 15
            / (unsafe { GetDpiForWindow(edit) }.max(1) * size) as i32)
            .max(12);
        if self.width.get() == width && self.ready.get() {
            return;
        }
        let result = instant::present(edit, |doc| unsafe {
            for item in &self.items {
                let r = doc.Range(item.at.start as i32, item.at.start as i32 + 1)?;
                if item.inline {
                    let height = r.GetPara()?.GetLineSpacing()? * 4. / 3.;
                    item.line_height.set(if height > 0. { height } else { 25. });
                }
                let (w, h, _) = item.dimensions((width - 8) as f32);
                let font = r.GetFont()?;
                font.SetSize(1.)?;
                font.SetHidden(tomFalse.0)?;
                font.SetBackColor(tomAutoColor.0)?;
                font.SetUnderline(tomNone.0)?;
                font.SetSpacing(if item.inline { (w + 2.) * 0.75 } else { 0. })?;
                if item.at.len() > 1 {
                    doc.Range(item.at.start as i32 + 1, item.at.end as i32)?
                        .GetFont()?
                        .SetHidden(tomTrue.0)?;
                }
                if !item.inline {
                    let para = doc
                        .Range(item.at.start as i32, item.at.end as i32)?
                        .GetPara()?;
                    para.SetIndents(0., 0., 0.)?;
                    para.SetLineSpacing(tomLineSpaceExactly.0, (h + 12.) * 0.75)?;
                    para.SetSpaceAfter(9.)?;
                }
            }
            Ok(())
        });
        self.ready.set(result.is_ok());
        self.width.set(width);
    }
    pub(super) fn paint(
        &self,
        edit: HWND,
        dc: HDC,
        p: Palette,
        body: RECT,
        scale: f32,
        first: usize,
    ) {
        if !self.ready.get() {
            return;
        }
        let mut visible = Vec::new();
        for item in &self.items {
            item.bounds.set(RECT::default());
        }
        for item in &self.items {
            if item.at.end < first {
                continue;
            }
            let point = position(edit, item.at.start);
            if point.y >= body.bottom {
                break;
            }
            let (w, h, k) = item.dimensions((self.width.get() - 8) as f32);
            let (w, h) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
            let x = if item.inline {
                point.x
            } else {
                (body.left + body.right - w) / 2
            };
            let line_height = (item.line_height.get() * scale).round() as i32;
            let y = point.y
                + if item.inline {
                    (line_height - h).max(0) / 2
                } else {
                    (6. * scale) as i32
                };
            if y + h <= body.top || y >= body.bottom {
                continue;
            }
            let rect = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            item.bounds.set(rect);
            if let Object::Preview(image, _) = &item.object {
                image.visible.set(true);
            }
            visible.push((item, point, rect, line_height, k));
        }
        // Drop old pixels before loading the next viewport. Multiple occurrences
        // of the same file share one allocation and one reservation.
        let mut budget = IMAGE_BUDGET;
        for image in &self.preview {
            image.retain_visible(&mut budget);
        }
        for (item, point, rect, line_height, k) in visible {
            let (x, y, w, h) = (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
            if item.inline {
                let after = position(edit, item.at.end);
                let end = if after.y == point.y {
                    after.x.min(body.right)
                } else {
                    x + w
                };
                fill(
                    dc,
                    RECT {
                        left: x,
                        top: point.y,
                        right: end,
                        bottom: point.y + line_height,
                    },
                    p.background,
                );
            } else {
                fill(
                    dc,
                    RECT {
                        left: body.left,
                        top: point.y,
                        right: body.right,
                        bottom: y + h + (6. * scale) as i32,
                    },
                    p.background,
                );
            }
            match &item.object {
                Object::Vector(scene) => {
                    viewer::render_print(dc, rect, scene, p, (x as f32, y as f32), scale * k)
                }
                Object::Picture(pic) => {
                    pic.paint(dc, x, y, w, h);
                }
                Object::Preview(image, alt) => {
                    if let Some(pic) = image.pixels(self, &mut budget) {
                        pic.paint(dc, x, y, w, h);
                    } else {
                        preview::fallback(dc, rect, p, alt);
                    }
                }
            }
        }
    }
    pub(super) fn diagrams(&self) -> impl Iterator<Item = usize> + '_ {
        self.items
            .iter()
            .filter(|i| i.diagram && i.bounds.get().bottom > 0)
            .map(|i| i.at.start)
    }
    pub(super) fn hit(&self, point: POINT) -> Option<usize> {
        self.items
            .iter()
            .find(|item| unsafe { PtInRect(&item.bounds.get(), point).as_bool() })
            .map(|i| i.at.start)
    }
}

impl View {
    /// First publication keeps both editor controls and their undo stacks.
    /// From this point relative images belong to the published file.
    pub(crate) fn bind_published_images(&self, doc: &ReadingDocument) {
        let Some(data) = view(self.edit) else { return };
        let mut media = Objects::new(doc, self.source(), self.palette);
        if self.instant() && !self.overlay_stale {
            media = media.instant(self.overlay.as_ref(), self.palette);
        }
        media.layout(self.edit, data.size.get());
        data.media.replace(media);
        unsafe {
            let _ = InvalidateRect(Some(self.edit), None, false);
        }
    }
}

#[test]
fn instant_images_reveal_reuse_pixels_and_keep_native_history() -> Result<()> {
    use windows::Win32::UI::Controls::EM_CANUNDO;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("正式目录");
    std::fs::create_dir(&root).unwrap();
    let picture = include_bytes!("../../../../../docs/screenshots/theme-warm.png");
    std::fs::write(root.join("图 1.png"), picture).unwrap();
    std::fs::write(dir.path().join("外部.png"), picture).unwrap();
    let source = "# 图文🌊\r\n\r\n![样本](图%201.png)\r\n\r\n行内 ![小图](图%201.png) 尾字\r\n\r\n![缺失](missing.png)\r\n\r\n![外部](../外部.png)\r\n\r\n末行";
    let raw = source.replace("\r\n", "\r");
    let doc =
        ReadingDocument::edited(&dir.path().join("临时/草稿.md"), source, &raw, false, 0).unwrap();
    let path = root.join("图文.md");
    let mut published = ReadingDocument::edited(&path, source, &raw, false, 0).unwrap();
    published.revision =
        justmd_native::save_source(doc.path(), source, &raw, false, 0, Some(&path)).unwrap();
    crate::host::with_window(|parent, _| unsafe {
        SetWindowPos(
            parent,
            None,
            0,
            0,
            1000,
            940,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        let prefs = Preferences::default();
        for choice in [0, crate::preferences::BODY_OPTIONS[2].len() - 1] {
            let mut body = prefs;
            body.body.select(2, choice);
            let reader = View::prepare(parent, &published, false, body)?;
            let canvas = view(reader.handle()).unwrap();
            let media = canvas.media.borrow();
            let item = media.items.iter().find(|i| i.inline).unwrap();
            let line = body.typography().spacing as f32 * 0.15;
            assert!(
                (item.line_height.get() - line).abs() < 0.2,
                "{} vs {line}",
                item.line_height.get()
            );
            assert!(item.dimensions(650.).1 <= line + 0.1);
        }
        let mut editor = View::prepare(parent, &doc, true, prefs)?;
        editor.set_instant(true)?;
        let edit = editor.edit;
        let data = view(edit).unwrap();
        assert!(data.media.borrow().items.is_empty());
        editor.bind_published_images(&published);
        let image_start = raw[..raw.find("![样本]").unwrap()].encode_utf16().count();
        let pixels = {
            let media = data.media.borrow();
            assert!(media.verify(edit, 2));
            assert_eq!(media.items[0].at.start, image_start);
            assert!(!media.items[0].inline && media.items[1].inline);
            media.cache["图%201.png"].picture.clone().unwrap()
        };
        let hidden = |at: usize| -> Result<bool> {
            let r = instant::document(edit)?.Range(at as i32, at as i32 + 1)?;
            Ok(r.GetFont()?.GetHidden()? == tomTrue.0)
        };
        assert!(hidden(image_start + 1)?);
        let dc = CreateCompatibleDC(None);
        SendMessageW(
            edit,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(PRF_CLIENT as isize)),
        );
        let _ = DeleteDC(dc);
        let r = data.media.borrow().items[0].bounds.get();
        assert!(r.bottom > r.top && r.right > r.left);
        let p = (((r.bottom + r.top) / 2) << 16) | ((r.left + r.right) / 2);
        send(edit, WM_LBUTTONDOWN, 0, p as isize);
        send(edit, WM_LBUTTONUP, 0, p as isize);
        editor.reveal()?;
        assert_eq!(editor.selection(), image_start..image_start);
        assert!(!hidden(image_start + 1)?);
        assert_eq!(data.media.borrow().items.len(), 1);
        editor.set_selection(0..0);
        editor.reveal()?;
        assert!(hidden(image_start + 1)?);
        {
            let media = data.media.borrow();
            assert!(media.verify(edit, 2));
            assert!(Rc::ptr_eq(
                &pixels,
                media.cache["图%201.png"].picture.as_ref().unwrap()
            ));
        }
        assert_eq!(send(edit, EM_CANUNDO, 0, 0), 0);
        let query = "样本".encode_utf16().chain([0]).collect::<Vec<_>>();
        let found = editor
            .find_after(&query, FINDREPLACE_FLAGS(0), 0)
            .expect("hidden alt text");
        assert_eq!(found, image_start + 2..image_start + 4);
        editor.select_match(found.clone());
        assert_eq!(
            editor.selection(),
            found,
            "hidden text must not expand the search hit"
        );
        editor.reveal()?;
        assert_eq!(editor.selection(), image_start + 2..image_start + 4);
        send(edit, EM_REPLACESEL, 1, w!("新图").as_ptr() as isize);
        assert_eq!(editor.content()?, raw.replace("样本", "新图"));
        editor.refresh_overlay(editor.content()?)?;
        editor.undo(false);
        editor.refresh_overlay(editor.content()?)?;
        assert_eq!(editor.content()?, raw);
        // Both endpoints are folded and the selection spans two paragraphs.
        editor.set_selection(0..0);
        editor.reveal()?;
        let second = raw.find("小图").unwrap();
        let end = raw[..second].encode_utf16().count() + 2;
        assert!(hidden(found.start)? && hidden(end - 1)?);
        let start = found.start;
        editor.apply_edit(Edit {
            range: start..end,
            text: "合并".into(),
            selection: start..start + 2,
        })?;
        let mut expected = raw.clone();
        expected.replace_range(raw.find("样本").unwrap()..second + "小图".len(), "合并");
        assert_eq!(editor.content()?, expected);
        editor.refresh_overlay(editor.content()?)?;
        assert_eq!(editor.selection(), start..start + 2);
        editor.undo(false);
        editor.refresh_overlay(editor.content()?)?;
        assert_eq!(editor.content()?, raw);
        editor.undo(true);
        editor.refresh_overlay(editor.content()?)?;
        assert_eq!(editor.content()?, expected);
        editor.undo(false);
        editor.refresh_overlay(editor.content()?)?;
        assert_eq!(editor.content()?, raw);
        // A click cannot use an old image coordinate before the pause timer.
        editor.invalidate_projection();
        assert!(data.stale.get());
        editor.refresh_overlay(editor.content()?)?;
        assert!(!data.stale.get());
        editor.set_instant(false)?;
        assert!(data.media.borrow().items.is_empty());
        assert!(!hidden(image_start + 1)?);
        Ok(())
    })?;
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    Ok(())
}

#[cfg(test)]
impl Objects {
    pub(super) fn verify(&self, edit: HWND, count: usize) -> bool {
        assert_eq!(self.items.len(), count);
        assert!(self.ready.get());
        let dpi = unsafe { GetDpiForWindow(edit) } as f32 / 96.;
        for item in &self.items {
            let (w, h, _) = item.dimensions((self.width.get() - 8) as f32);
            let first = position(edit, item.at.start);
            let next = position(edit, item.at.end + usize::from(!item.inline));
            if item.inline {
                assert!(next.y > first.y || (next.x - first.x) as f32 >= w * dpi - 1.);
            } else {
                assert!(
                    (next.y - first.y) as f32 >= h * dpi - 1.,
                    "{:?} starts at y={}, needs {h}, next y={}",
                    item.at,
                    first.y,
                    next.y
                );
            }
        }
        true
    }
}
