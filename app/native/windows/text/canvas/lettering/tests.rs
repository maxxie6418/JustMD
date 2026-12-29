use super::*;

// No HWND or DC. Compare against the independent width of the preceding
// text, then simulate RichEdit's soft-wrap and mismatched caret positions.
#[test]
fn soft_wrap_checks_the_last_cluster_before_the_next_line() -> Result<()> {
    let fonts: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let font = unsafe {
        fonts.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            15.,
            w!("zh-CN"),
        )?
    };
    let layout = |text: &[u16]| unsafe { fonts.CreateTextLayout(text, &font, 664., 25.) };
    let prefix: Vec<_> = "海岸观察，今天风向稳定。".encode_utf16().collect();
    let mut bounds = DWRITE_TEXT_METRICS::default();
    unsafe { layout(&prefix)?.GetMetrics(&mut bounds)? };
    let x = 168 + bounds.width.round() as i32;
    for last in ["船", "🔭"] {
        let mut line = Line {
            text: prefix.iter().copied().chain(last.encode_utf16()).collect(),
            rect: RECT {
                left: 168,
                top: 25,
                right: 832,
                bottom: 50,
            },
            wrapped: Some((70412, 25)),
            family: "Microsoft YaHei UI".into(),
            height: 150,
            weight: 400,
            ink: 0,
        };
        let shape = layout(&line.text)?;
        let width = line
            .width(&shape, |i| {
                assert_eq!(i, 70412 + prefix.len());
                POINT { x, y: 25 }
            })
            .expect("last cluster should be on the current line");
        assert!(width > x - 168 && width < 664);
        assert!(line.width(&shape, |_| POINT { x: 168, y: 50 }).is_none());
        assert!(line.width(&shape, |_| POINT { x: x - 6, y: 25 }).is_none());
        line.wrapped = None;
        line.rect.right = 168 + width;
        assert_eq!(line.width(&shape, |_| unreachable!()), Some(width));
    }
    Ok(())
}
