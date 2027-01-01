//! Direct2D painter unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

#[test]
fn failed_end_draw_requests_one_repaint_until_a_successful_frame() -> windows_core::Result<()> {
    let mut painter = Painter::new(96, 100)?;
    let failure = || {
        Err(windows_core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ))
    };
    assert!(!painter.take_retry_paint());
    painter.finish_draw(failure());
    assert!(painter.take_retry_paint());
    assert!(!painter.take_retry_paint());
    painter.finish_draw(failure());
    assert!(
        !painter.take_retry_paint(),
        "a persistent device failure must not spin"
    );
    painter.finish_draw(Ok(()));
    assert!(!painter.take_retry_paint());
    painter.finish_draw(failure());
    assert!(painter.take_retry_paint());
    Ok(())
}

#[test]
fn widths_survive_paper_to_sidebar_style_changes() -> windows_core::Result<()> {
    let mut painter = Painter::new(96, 100)?;
    for scale in [100, 110, 95] {
        painter.set_font_scale(scale);
        for style in [
            FontStyle::PaperBrand,
            FontStyle::PaperEdition,
            FontStyle::PaperCaption,
            FontStyle::PaperValue,
            FontStyle::PaperStrong,
            FontStyle::PaperReading,
            FontStyle::PaperReadingStrong,
            FontStyle::FluentSmallMed,
            FontStyle::NeutralSmSemi,
        ] {
            let w = painter.measure_text_width("12.34", style);
            assert!(w > 0.0);
            assert_eq!(w, painter.measure_text_width("12.34", style));
        }
    }
    Ok(())
}

#[test]
fn set_language_rebuilds_formats_and_clears_caches() -> windows_core::Result<()> {
    let mut painter = Painter::new(96, 100)?;
    let initial = painter.language();
    let target = if initial == ResolvedLang::ZhCn {
        ResolvedLang::EnUs
    } else {
        ResolvedLang::ZhCn
    };
    let _ = painter.text_layout("hello", FontStyle::Body, 120.0, 24.0, TextAlign::Left)?;
    let _ = painter.measure_text_width("hello", FontStyle::Body);
    assert!(!painter.text_layout_cache.borrow().is_empty());
    assert!(!painter.text_width_cache.borrow()[FontStyle::Body as usize].is_empty());
    painter.set_language(target);
    assert_eq!(painter.language(), target);
    assert!(painter.text_layout_cache.borrow().is_empty());
    assert!(painter.text_width_cache.borrow()[FontStyle::Body as usize].is_empty());
    assert!(painter.vector_icons.borrow().is_empty());
    Ok(())
}

#[test]
fn telemetry_review_gaps_split_both_line_and_area() {
    let samples = [f32::NAN, 0.0, 1.0, f32::NAN, 4.0, 3.0, f32::NAN];
    assert_eq!(
        measured_segments(&samples).collect::<Vec<_>>(),
        [1..3, 4..6]
    );
    assert!(measured_segments(&[f32::NAN; 60]).next().is_none());
}

#[test]
fn text_layouts_reuse_keys_evict_fifo_and_reset_with_fonts() -> windows_core::Result<()> {
    let mut painter = Painter::new(96, 100)?;
    let first = painter.text_layout("cached", FontStyle::Body, 100.0, 24.0, TextAlign::Left)?;
    assert_eq!(
        first,
        painter.text_layout("cached", FontStyle::Body, 100.0, 24.0, TextAlign::Left)?
    );
    for (style, w, h, align) in [
        (FontStyle::Small, 100.0, 24.0, TextAlign::Left),
        (FontStyle::Body, 99.0, 24.0, TextAlign::Left),
        (FontStyle::Body, 100.0, 23.0, TextAlign::Left),
        (FontStyle::Body, 100.0, 24.0, TextAlign::Center),
        (FontStyle::Body, 100.0, 24.0, TextAlign::Right),
    ] {
        assert_ne!(first, painter.text_layout("cached", style, w, h, align)?);
    }
    let lru_cold = painter
        .text_layout_cache
        .borrow()
        .head
        .ne(&usize::MAX)
        .then(|| {
            let cache = painter.text_layout_cache.borrow();
            cache.nodes[cache.nodes[cache.head].next].key.clone()
        });
    for i in 0..TEXT_LAYOUT_CAPACITY - 6 {
        painter.text_layout(
            &i.to_string(),
            FontStyle::Small,
            100.0,
            24.0,
            TextAlign::Left,
        )?;
    }
    // Accessing `first` renews it in LRU so subsequent numeric churn does not evict it.
    assert_eq!(
        first,
        painter.text_layout("cached", FontStyle::Body, 100.0, 24.0, TextAlign::Left)?
    );
    painter.text_layout("overflow", FontStyle::Small, 100.0, 24.0, TextAlign::Left)?;
    {
        let cache = painter.text_layout_cache.borrow();
        assert_eq!(cache.len(), TEXT_LAYOUT_CAPACITY);
        let hot_key = TextLayoutKey {
            text: "cached".to_string(),
            style: FontStyle::Body,
            width: 100.0f32.to_bits(),
            height: 24.0f32.to_bits(),
            align: TextAlign::Left,
            font_scale_pct: 100,
        };
        assert!(cache.contains_key(&hot_key));
        assert!(lru_cold.is_some_and(|key| !cache.contains_key(&key)));
    }
    let old_width = painter.measure_text_width("cached", FontStyle::Body);
    painter.set_font_scale(110);
    assert!(painter.text_layout_cache.borrow().is_empty());
    assert!(
        painter
            .text_width_order
            .borrow()
            .iter()
            .all(VecDeque::is_empty)
    );
    assert!(painter.measure_text_width("cached", FontStyle::Body) > old_width);
    assert_ne!(
        first,
        painter.text_layout("cached", FontStyle::Body, 100.0, 24.0, TextAlign::Left)?
    );
    painter.discard_resources();
    assert!(painter.text_layout_cache.borrow().is_empty());
    Ok(())
}

#[test]
fn hit_testing_stays_left_aligned_after_center_and_right_layouts() -> windows_core::Result<()> {
    let painter = Painter::new(96, 100)?;
    let text = "A???e\u{301}Z";
    let left = painter.text_layout(text, FontStyle::Small, 4096.0, 64.0, TextAlign::Left)?;
    let width = painter.measure_text_width(text, FontStyle::Small);
    assert!(width > 0.0);
    for align in [TextAlign::Center, TextAlign::Right] {
        let aligned = painter.text_layout(text, FontStyle::Small, 4096.0, 64.0, align)?;
        assert_ne!(left, aligned);
        assert_eq!(
            painter.hit_test_text_offset(text, FontStyle::Small, width + 1.0),
            text.len()
        );
        assert_eq!(painter.hit_test_text_offset(text, FontStyle::Small, 0.1), 0);
        let mut position = 0;
        for ch in text.chars() {
            for trailing in [false, true] {
                let mut x = 0.0;
                let mut y = 0.0;
                let mut hit = DWRITE_HIT_TEST_METRICS::default();
                // SAFETY: position is within text; layout and all output pointers are live.
                unsafe {
                    left.HitTestTextPosition(position, trailing, &mut x, &mut y, &mut hit)?;
                }
                let offset = painter.hit_test_text_offset(text, FontStyle::Small, x);
                assert!(text.is_char_boundary(offset));
            }
            position += ch.len_utf16() as u32;
        }
    }
    assert_eq!(painter.text_layout_cache.borrow().len(), 3);
    Ok(())
}

fn render_pixels(
    painter: &Painter,
    draw: impl FnOnce(&ID2D1RenderTarget, &ID2D1SolidColorBrush),
) -> windows_core::Result<Vec<u8>> {
    use windows::Win32::Graphics::Direct2D::{
        D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_GDI_COMPATIBLE, D2D1_DC_INITIALIZE_MODE_COPY,
        ID2D1GdiInteropRenderTarget,
    };
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, SRCCOPY, SelectObject,
    };
    use windows_core::Interface;
    let Some(target) = painter.target.as_ref() else {
        return Err(windows_core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ));
    };
    let size = D2D_SIZE_U {
        width: 640,
        height: 240,
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.width as i32,
            biHeight: -(size.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: all COM resources are live; each acquired DC/bitmap is released after copying.
    unsafe {
        let rt = target.CreateCompatibleRenderTarget(
            None,
            Some(&size),
            None,
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_GDI_COMPATIBLE,
        )?;
        let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F {
            r: 0.94,
            g: 0.94,
            b: 0.94,
            a: 1.0,
        }));
        draw(&rt, &brush);
        let interop: ID2D1GdiInteropRenderTarget = rt.cast()?;
        let dc = interop.GetDC(D2D1_DC_INITIALIZE_MODE_COPY)?;
        let result = (|| -> windows_core::Result<Vec<u8>> {
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let copy_dc = CreateCompatibleDC(Some(dc));
            if copy_dc.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err(windows_core::Error::from_thread());
            }
            let old = SelectObject(copy_dc, bitmap.into());
            let copied = BitBlt(
                copy_dc,
                0,
                0,
                size.width as i32,
                size.height as i32,
                Some(dc),
                0,
                0,
                SRCCOPY,
            );
            let pixels = copied.map(|()| {
                // SAFETY: the 32-bit DIB has width*height*4 initialized bytes after BitBlt.
                std::slice::from_raw_parts(
                    bits.cast::<u8>(),
                    (size.width * size.height * 4) as usize,
                )
                .to_vec()
            });
            SelectObject(copy_dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(copy_dc);
            pixels
        })();
        interop.ReleaseDC(None)?;
        rt.EndDraw(None, None)?;
        result
    }
}

#[test]
fn network_charts_render_below_one_megabyte_per_second() -> windows_core::Result<()> {
    // SAFETY: STATIC is built in; this test owns the hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Velt network chart scale test"),
            WS_POPUP,
            0,
            0,
            640,
            240,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> windows_core::Result<()> {
        let mut painter = Painter::new(96, 100)?;
        painter.set_render_preference(RenderPreference::Software);
        let black = D2D1_COLOR_F {
            a: 1.0,
            ..Default::default()
        };
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        painter.begin(hwnd, black)?;
        painter.draw_sparkline(
            Rect::new(20.0, 20.0, 100.0, 100.0),
            &[0.125; 2],
            0.5,
            2.0,
            white,
        );
        painter.draw_area_chart(
            0,
            1,
            Rect::new(160.0, 20.0, 100.0, 100.0),
            &[0.125; 2],
            0.5,
            ChartColors {
                stroke: white,
                fill: black,
                grid: black,
            },
        );
        let target = painter.target.as_ref().unwrap();
        // SAFETY: the bitmap matches the live target's dimensions and pixel format.
        let bitmap = unsafe {
            target.Flush(None, None)?;
            let bitmap = target.CreateBitmap(
                target.GetPixelSize(),
                None,
                0,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: target.GetPixelFormat(),
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )?;
            bitmap.CopyFromRenderTarget(None, target, None)?;
            target.EndDraw(None, None)?;
            bitmap
        };
        let pixels = render_pixels(&painter, |target, _| {
            // SAFETY: bitmap and target share the same Direct2D resource domain.
            unsafe {
                target.DrawBitmap(
                    &bitmap,
                    None,
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        })?;
        let brightness = |x: usize, y: usize| pixels[(y * 640 + x) * 4];
        assert!(brightness(70, 94) > 200, "sparkline must use the 0.5 scale");
        assert!(brightness(70, 107) < 10, "sparkline must not clamp to 1.0");
        assert!(
            brightness(210, 89) > 150,
            "area chart must use the 0.5 scale"
        );
        Ok(())
    })();
    // SAFETY: rendering has finished and this test owns hwnd.
    unsafe { DestroyWindow(hwnd)? };
    result
}

#[test]
fn cached_icons_and_text_match_direct_rendering() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: STATIC is built in; the hidden window belongs to this test.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Velt render comparison"),
            WS_POPUP,
            0,
            0,
            640,
            240,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let mut painter = Painter::new(96, 100)?;
        painter.set_render_preference(RenderPreference::Software);
        painter.ensure_target(hwnd)?;
        let icons = [
            SidebarIcon::Processes,
            SidebarIcon::Performance,
            SidebarIcon::Startup,
            SidebarIcon::Users,
            SidebarIcon::Services,
            SidebarIcon::Hunter,
            SidebarIcon::MemoryCleaner,
            SidebarIcon::Settings,
            SidebarIcon::Kernel,
        ];
        for dpi in [96, 120, 144] {
            painter.set_dpi(dpi);
            for scale in [95, 100, 110] {
                painter.set_font_scale(scale);
                for intensity in [0.15, 0.75] {
                    let color = D2D1_COLOR_F {
                        r: intensity,
                        g: intensity,
                        b: intensity,
                        a: 1.0,
                    };
                    let side = 16.0 * painter.font_scale();
                    let rects = icons
                        .map(|icon| Rect::new(10.0 + icon as u8 as f32 * 36.0, 12.5, side, side));
                    for (&icon, &rect) in icons.iter().zip(&rects) {
                        painter.draw_sidebar_icon(icon, rect, color);
                    }
                    painter.draw_vector_icon(
                        VectorIcon::Placeholder,
                        Rect::new(10.0, 48.5, 24.0, 24.0),
                        [color; 3],
                    );
                    let direct = render_pixels(&painter, |target, brush| {
                        let canvas = VectorCanvas {
                            factory: &painter.factory,
                            target,
                            brush,
                            round_style: painter.round_style.as_ref(),
                        };
                        for (&icon, &rect) in icons.iter().zip(&rects) {
                            canvas.draw_sidebar_icon(icon, rect, color);
                        }
                        canvas.draw_placeholder(Rect::new(10.0, 48.5, 24.0, 24.0), [color; 3]);
                    })?;
                    let cached = render_pixels(&painter, |target, _| {
                        for (key, cached) in painter.vector_icons.borrow().iter() {
                            let rect = match key.icon {
                                VectorIcon::Sidebar(icon) => rects[icon as usize],
                                VectorIcon::Placeholder | VectorIcon::Glyph(_) => {
                                    Rect::new(10.0, 48.5, 24.0, 24.0)
                                }
                            };
                            let left = rect.x - f32::from_bits(key.rect[0]) + cached.bounds.x;
                            let top = rect.y - f32::from_bits(key.rect[1]) + cached.bounds.y;
                            let dest = D2D_RECT_F {
                                left,
                                top,
                                right: left + cached.bounds.w,
                                bottom: top + cached.bounds.h,
                            };
                            // SAFETY: cached bitmap and target share the same resource domain.
                            unsafe {
                                target.DrawBitmap(
                                    &cached.bitmap,
                                    Some(&dest),
                                    1.0,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                    })?;
                    let max_delta = direct
                        .iter()
                        .zip(&cached)
                        .enumerate()
                        .filter(|(i, _)| i % 4 != 3)
                        .map(|(_, (a, b))| a.abs_diff(*b))
                        .max()
                        .unwrap_or(0);
                    assert!(
                        max_delta <= 40,
                        "icon raster delta {max_delta}, dpi {dpi}, scale {scale}, color {intensity}"
                    );
                    painter.vector_icons.borrow_mut().clear();
                    painter.vector_icon_order.borrow_mut().clear();
                }
            }
        }
        painter.set_dpi(96);
        let text = "Process ?? ?? ellipsis long label";
        let color = D2D1_COLOR_F {
            r: 0.1,
            g: 0.1,
            b: 0.1,
            a: 1.0,
        };
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            let layout = painter.text_layout(text, FontStyle::Small, 130.0, 24.0, align)?;
            let direct = render_pixels(&painter, |target, brush| {
                let wide: Vec<_> = text.encode_utf16().collect();
                // SAFETY: format and buffer outlive the draw; rect and brush are live.
                unsafe {
                    let alignment = match align {
                        TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                        TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                        TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    };
                    let _ = painter.fmt_small.SetTextAlignment(alignment);
                    brush.SetColor(&color);
                    target.DrawText(
                        &wide,
                        &painter.fmt_small,
                        &Rect::new(10.0, 10.0, 130.0, 24.0).to_d2d(),
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let _ = painter
                        .fmt_small
                        .SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                }
            })?;
            let cached = render_pixels(&painter, |target, brush| {
                // SAFETY: layout and brush are live resources on the test thread.
                unsafe {
                    brush.SetColor(&color);
                    target.DrawTextLayout(
                        Vector2 { X: 10.0, Y: 10.0 },
                        &layout,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            })?;
            assert_eq!(direct, cached, "text rendering {align:?}");
        }
        Ok(())
    })();
    // SAFETY: all rendering has finished; the test owns hwnd.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn software_resources_are_bounded_reused_and_recreated() -> windows_core::Result<()> {
    // SAFETY: STATIC is a built-in class; this test owns the hidden window.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("Velt painter test"),
            WS_POPUP,
            0,
            0,
            320,
            200,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> windows_core::Result<()> {
        let mut painter = Painter::new(96, 100)?;
        painter.set_render_preference(RenderPreference::Software);
        let color = D2D1_COLOR_F {
            r: 0.3,
            g: 0.4,
            b: 0.5,
            a: 1.0,
        };
        let rect = Rect::new(1.0, 1.0, 100.0, 24.0);
        painter.begin(hwnd, color)?;
        painter.fill_rect(rect, &color);
        // SAFETY: begin created a live render target; reads only inspect its draw state.
        unsafe {
            assert_eq!(
                painter.target.as_ref().map(|t| t.GetAntialiasMode()),
                Some(D2D1_ANTIALIAS_MODE_ALIASED)
            );
        }
        painter.fill_rounded_rect(rect, 4.0, &color);
        // SAFETY: target remains live between begin and end.
        unsafe {
            assert_eq!(
                painter.target.as_ref().map(|t| t.GetAntialiasMode()),
                Some(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
            );
        }
        painter.draw_line(0.0, 0.0, 100.0, 0.0, 1.0, &color);
        // SAFETY: target remains live between begin and end.
        unsafe {
            assert_eq!(
                painter.target.as_ref().map(|t| t.GetAntialiasMode()),
                Some(D2D1_ANTIALIAS_MODE_ALIASED)
            );
        }
        painter.draw_line(0.0, 0.0, 100.0, 100.0, 1.0, &color);
        // SAFETY: target remains live between begin and end.
        unsafe {
            assert_eq!(
                painter.target.as_ref().map(|t| t.GetAntialiasMode()),
                Some(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
            );
        }
        let label = "进程 😀 e\u{301}";
        let values = [0.0, 50.0, 20.0, 100.0];
        let colors = ChartColors {
            stroke: color,
            fill: color,
            grid: color,
        };
        painter.draw_area_chart(0, 1, rect, &values, 100.0, colors);
        let first = painter.charts.borrow()[0].as_ref().map(|c| c.line.clone());
        painter.draw_area_chart(0, 1, rect, &values, 100.0, colors);
        assert_eq!(
            first,
            painter.charts.borrow()[0].as_ref().map(|c| c.line.clone())
        );
        painter.draw_area_chart(0, 2, rect, &values, 100.0, colors);
        assert_ne!(
            first,
            painter.charts.borrow()[0].as_ref().map(|c| c.line.clone())
        );
        painter.draw_area_chart_x(
            0,
            3,
            rect,
            (&values, &[0.1, 0.2, 0.5, 0.9], &[]),
            100.0,
            colors,
        );
        let charts = painter.charts.borrow();
        let chart = charts[0].as_ref().expect("chart geometry");
        // SAFETY: the closed paths belong to this painter; no transform is supplied.
        let bounds = unsafe { chart.area.GetBounds(None)? };
        assert!(
            (bounds.left - (rect.x + rect.w * 0.1)).abs() < 0.01,
            "bounds={bounds:?}, key={:?}",
            chart.key
        );
        assert!((bounds.right - (rect.x + rect.w * 0.9)).abs() < 0.01);
        drop(charts);
        painter.draw_fitted_text(label, Rect::new(2.0, 2.0, 20.0, 12.0), color);
        let mut transform = Matrix3x2::default();
        // SAFETY: begin created the live target and transform is writable stack storage.
        unsafe {
            painter
                .target
                .as_ref()
                .unwrap()
                .GetTransform(&mut transform);
        }
        assert_eq!(transform, Matrix3x2::identity());
        painter.draw_text(label, rect, FontStyle::Body, TextAlign::Left, &color);
        let layout_count = painter.text_layout_cache.borrow().len();
        for y in [2.0, 80.25, 3.75, -10.5] {
            painter.draw_text(
                label,
                Rect { y, ..rect },
                FontStyle::Body,
                TextAlign::Left,
                &color,
            );
        }
        assert_eq!(painter.text_layout_cache.borrow().len(), layout_count);
        let width = painter.measure_text_width(label, FontStyle::Body);
        assert!(width > 0.0);
        let buffer_ptr = painter.utf16_buf.borrow().as_ptr();
        for _ in 0..60 {
            assert_eq!(painter.measure_text_width(label, FontStyle::Body), width);
            painter.draw_text(label, rect, FontStyle::Body, TextAlign::Left, &color);
            assert_eq!(painter.utf16_buf.borrow().as_ptr(), buffer_ptr);
        }
        for idx in 0..1026 {
            painter.measure_text_width(&idx.to_string(), FontStyle::Small);
        }
        assert_eq!(
            painter.text_width_cache.borrow()[FontStyle::Small as usize].len(),
            1024
        );
        assert!(!painter.text_width_cache.borrow()[FontStyle::Small as usize].contains_key("0"));
        assert!(painter.text_width_cache.borrow()[FontStyle::Small as usize].contains_key("1025"));
        let pixels = IconPixels {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        for idx in 0..513 {
            painter.draw_icon(&idx.to_string(), Some(&pixels), rect, color, color, color);
        }
        assert_eq!(painter.bitmap_cache.len(), 512);
        assert!(!painter.bitmap_cache.contains_key("0"));
        assert!(painter.bitmap_cache.get("512").is_some_and(Option::is_some));
        painter.end();
        painter.discard_resources();
        assert!(painter.target.is_none());
        assert!(painter.charts.borrow().iter().all(Option::is_none));
        assert!(painter.brush.is_none());
        assert!(painter.bitmap_cache.is_empty());
        assert!(painter.bitmap_order.is_empty());
        assert!(painter.vector_icons.borrow().is_empty());
        assert!(painter.vector_icon_order.borrow().is_empty());
        assert!(painter.text_layout_cache.borrow().is_empty());
        assert!(
            painter
                .text_width_cache
                .borrow()
                .iter()
                .all(HashMap::is_empty)
        );
        assert!(painter.utf16_buf.borrow().capacity() <= 512);
        painter.begin(hwnd, color)?;
        painter.draw_icon("0", Some(&pixels), rect, color, color, color);
        painter.draw_text(label, rect, FontStyle::Body, TextAlign::Left, &color);
        assert!(painter.bitmap_cache.get("0").is_some_and(Option::is_some));
        painter.end();

        Ok(())
    })();
    // SAFETY: hwnd was created above and is no longer used by the painter.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

#[test]
fn unavailable_seconds_and_source_changes_split_geometry() {
    let vals = [f32::NAN, 1.0, 2.0, f32::NAN, 0.0, 3.0, 4.0, f32::NAN];
    assert_eq!(
        super::measured_segments(&vals).collect::<Vec<_>>(),
        [1..3, 4..7]
    );
    assert_eq!(
        super::split_measurements(&vals, &[false, false, false, false, false, true])
            .collect::<Vec<_>>(),
        [1..3, 4..5, 5..7]
    );
}
