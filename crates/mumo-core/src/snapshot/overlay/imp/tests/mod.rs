use super::*;
use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, GetSysColor};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IsWindowVisible, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SendMessageW,
};

#[test]
fn native_overlay_selects_translation_and_releases_capture_for_peek() {
    let mut patch = Patch::status("選択する訳文です", 200);
    (patch.x, patch.y, patch.h, patch.em) = (14, 20, 44, 20.0);
    let region = Region {
        x: unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } - 1024,
        y: unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } - 1024,
        w: 300,
        h: 120,
    };
    show_patches(region, vec![patch], false);
    let window = HWND(hwnd() as *mut c_void);
    let (start, end) = OVERLAY.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = &mut *ui;
        let patch = &ui.patches[0];
        let renderer = ui
            .renderer
            .get_or_insert_with(|| DWriteRenderer::new().expect("DirectWrite renderer"));
        let width = renderer.measure_prefix_width(patch, "選択する");
        let y = patch.y + patch.h / 2;
        ((patch.x, y), (patch.x + width, y))
    });
    let pack = |x: i32, y: i32| LPARAM(x as u16 as isize | ((y as u16 as isize) << 16));
    let send = |message, x, y| unsafe { SendMessageW(window, message, None, Some(pack(x, y))) };
    let hit = send(WM_NCHITTEST, region.x + start.0 + 2, region.y + start.1);
    let gap = send(WM_NCHITTEST, region.x + 4, region.y + 6);
    send(WM_LBUTTONDOWN, start.0, start.1);
    send(WM_MOUSEMOVE, end.0, end.1);
    send(WM_LBUTTONUP, end.0, end.1);
    let selected = selected_text();
    set_peeking(true);
    let peeking = (selected_text(), unsafe {
        GetCapture() != window && !IsWindowVisible(window).as_bool()
    });
    close();
    assert_eq!(hit, LRESULT(HTCLIENT as isize));
    assert_eq!(gap, LRESULT(HTTRANSPARENT as isize));
    assert_eq!(selected.as_deref(), Some("選択する"));
    assert_eq!(peeking, (None, true));
}

#[test]
fn native_gothic_lettering_stays_sans_at_multiple_sizes() {
    let (w, h) = (350, 68);
    let surface = unsafe { DibSurface::new(w, h) }.expect("DIB surface");
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    for font_size in [18.0, 24.0, 36.0] {
        let mut patch = Patch::status("国回日目 画面設定", w);
        patch.source = patch.text.clone();
        patch.h = h;
        patch.em = font_size;
        patch.bg = 0x00FF_FFFF;
        patch.fg = 0;
        renderer.fit_patch(&mut patch, 96);
        assert_eq!(patch.rendered, patch.text);
        assert!(renderer.render_to_dc(surface.hdc, w, h, &[patch], None));
        let pixels = unsafe { surface.as_bytes() };
        let glyphs = patch::glyphs(
            pixels,
            w as usize,
            h as usize,
            (0, 0, w, h),
            Some("国回日目 画面設定"),
        )
        .expect("native Gothic ink");
        assert_eq!(glyphs.family, patch::FontFamily::Sans, "{font_size}px");
    }
}

#[test]
fn native_picture_repair_does_not_cover_neighboring_pixels() {
    let (w, h) = (200, 42);
    let mut source = [12, 24, 40, 255].repeat((w * h) as usize);
    for row in 0..h {
        for col in 10..12 {
            let i = ((row * w + col) * 4) as usize;
            source[i..i + 3].copy_from_slice(&[90, 60, 40]);
        }
    }
    for row in 12..20 {
        for col in 8..14 {
            let i = ((row * w + col) * 4) as usize;
            source[i..i + 3].fill(255);
        }
    }
    let mut patch = Patch::status("Save", 180);
    (patch.x, patch.y, patch.h, patch.em) = (4, 4, 30, 15.0);
    patch.align = patch::TextAlign::Right;
    patch.fg = 0x00FF_FFFF;
    patch.keep_picture(&source, w as usize, h as usize);
    let mut renderer = DWriteRenderer::new().expect("DirectWrite renderer");
    renderer.fit_patch(&mut patch, 96);
    assert_eq!(patch.rendered, patch.text);

    let surface = unsafe { DibSurface::new(w, h) }.expect("DIB surface");
    assert!(renderer.render_to_dc(surface.hdc, w, h, &[patch], None));
    let pixels = unsafe { surface.as_bytes() };
    let at = |x, y| {
        let i = ((y * w + x) * 4) as usize;
        &pixels[i..i + 4]
    };
    assert_eq!(at(10, 16), [90, 60, 40, 255]);
    assert_eq!(at(10, 11), [0, 0, 0, 0]);
    assert_eq!(at(14, 16), [0, 0, 0, 0]);
}

#[test]
fn dwrite_keeps_the_complete_translation_when_it_shrinks_text() {
    let (width, height) = (470, 196);
    let mut label = Patch::status("プロジェクトロードマップを開く", 100);
    label.source_bounds = Some([18, 18, 118, 44]);
    let mut paragraph = Patch::status(
        "ファイルを保存してください。変更内容は次に開いたときに表示されます。",
        230,
    );
    let mut crowded = Patch::status("変更内容を保存する", 76);
    let mut too_narrow = Patch::status("安全に表示できない訳文", 2);
    for (p, y, h, max_w, max_h, one_line) in [
        (&mut label, 18, 26, 418, 26, true),
        (&mut paragraph, 60, 26, 230, 92, false),
        (&mut crowded, 154, 26, 76, 26, true),
        (&mut too_narrow, 182, 14, 2, 14, true),
    ] {
        (p.x, p.y, p.h, p.max_w, p.max_h) = (18, y, h, max_w, max_h);
        (p.em, p.one_line, p.bg, p.fg) = (20.0, one_line, 0x00F2EBDE, 0x00201C18);
    }
    let mut patches = [label, paragraph, crowded, too_narrow];

    let mut renderer = DWriteRenderer::new().expect("DirectWrite/Direct2D renderer");
    for patch in &mut patches {
        renderer.fit_patch(patch, 96);
    }
    let surface = unsafe { DibSurface::new(width, height) }.expect("DIB surface");
    assert!(renderer.render_to_dc(
        surface.hdc,
        width,
        height,
        &patches,
        Some(Selection::Range {
            anchor: TextPosition {
                patch: 0,
                offset: 0,
            },
            head: TextPosition {
                patch: 0,
                offset: "プロ".len(),
            },
        }),
    ));
    let pixels = unsafe { surface.as_bytes() }.to_vec();

    assert_eq!(patches[0].font_size, 20.0);
    assert_eq!(patches[0].rendered, patches[0].text);
    assert_eq!(patches[1].font_size, 20.0);
    assert!(patches[1].rendered.contains('\n'));
    assert_eq!(patches[2].rendered.replace('\n', ""), patches[2].text);
    assert!((9.0..20.0).contains(&patches[2].font_size));
    assert_eq!(patches[2].h, 26);
    assert!(patches[3].rendered.is_empty());

    // Outside all patches (e.g. (0, 0)), ULW_ALPHA target stays fully transparent.
    assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
    let refused = ((patches[3].y * width + patches[3].x) * 4) as usize;
    assert_eq!(&pixels[refused..refused + 4], &[0, 0, 0, 0]);
    // Growing the text into free space must not paint a wider background.
    assert!(patches[0].x + patches[0].w > 119);
    let next_to_source = ((patches[0].y * width + 119) * 4) as usize;
    assert_eq!(&pixels[next_to_source..next_to_source + 4], &[0, 0, 0, 0]);

    let [r, g, b, _] = unsafe { GetSysColor(COLOR_HIGHLIGHT) }.to_le_bytes();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[..3] == [b, g, r] && pixel[3] == 255)
    );
    for p in &patches[..3] {
        // Inside patch rect is opaque.
        let corner = ((p.y * width + p.x) * 4) as usize;
        assert_eq!(pixels[corner + 3], 255);
        assert!(
            (p.y..p.y + p.h).any(|y| {
                let row = ((y * width + p.x) * 4) as usize;
                pixels[row..row + p.w as usize * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|bgra| bgra[..3].iter().all(|&channel| channel < 128))
            }),
            "The DirectWrite renderer painted no text for {:?}",
            p.rendered
        );
    }
}

#[test]
fn missing_renderer_skips_presentation_and_hit_testing() {
    let mut patch = Patch::status("Text", 100);
    patch.h = 30;
    patch.rendered = patch.text.clone();
    OVERLAY.with(|ui| {
        let mut ui = ui.borrow_mut();
        ui.renderer = None;
        ui.size = SIZE { cx: 100, cy: 30 };
        ui.patches = vec![patch];
    });
    let hwnd = HWND::default();
    assert!(!unsafe { present_overlay(hwnd) });
    assert!(unsafe { text_position(hwnd, POINT { x: 1, y: 1 }, true) }.is_none());
    clear_patches();
}
