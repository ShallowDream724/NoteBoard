use super::*;
use cpui::{App, Context, Offscreen, Theme};
use noteboard_preview::pdf_text::TextBounds;
use std::{
    io::Write,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

struct Pane {
    pdf: PdfView,
    path: PathBuf,
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.pdf.ui(ui, &self.path, 760.0, 580.0);
    }
}

#[test]
#[ignore = "requires the packaged PDFium DLL next to the test executable"]
fn moving_to_high_dpi_and_pinching_replaces_cached_pages_and_stale_tiles() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("缩放测试.pdf");
    write_fixture(&path);
    let mut pane = Pane {
        pdf: PdfView::default(),
        path,
    };
    let mut ctx = Context::new(Theme::light());
    let mut screen = Offscreen::new(760., 580., 1.).unwrap();
    let wait_rendered = |ctx: &mut Context, screen: &mut Offscreen, pane: &mut Pane| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            ctx.frame(screen, pane);
            let pdf = &pane.pdf;
            assert!(pdf.bitmap_bytes <= PIXEL_BUDGET);
            if !pdf.visible_bitmaps.is_empty()
                && pdf.visible_bitmaps.iter().all(|r| {
                    pdf.bitmaps
                        .iter()
                        .any(|b| b.request == *r && b.pixels.is_ok())
                })
            {
                break;
            }
            assert!(Instant::now() < deadline, "PDF did not settle after zoom");
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait_rendered(&mut ctx, &mut screen, &mut pane);
    let normal = pane.pdf.visible_bitmaps[0].raster;
    screen = Offscreen::new(760., 580., 2.).unwrap();
    wait_rendered(&mut ctx, &mut screen, &mut pane);
    let dense = pane.pdf.visible_bitmaps[0].raster;
    assert_eq!(dense.width, normal.width * 2);
    for factor in [1.3, 1.75, 1.8, 2.0] {
        ctx.input.pinch = Some(cpui::Pinch {
            factor,
            center: (366., 284.),
        });
        ctx.frame(&mut screen, &mut pane);
    }
    wait_rendered(&mut ctx, &mut screen, &mut pane);
    assert_eq!(pane.pdf.zoom(), 8.);
    assert!(
        pane.pdf
            .visible_bitmaps
            .iter()
            .any(|r| { !r.raster.is_full() && r.raster.page_width == dense.width * 8 })
    );
    ctx.input.pointer = Some((360., 282.));
    ctx.input.scroll = 900.;
    let before = pane.pdf.view.y;
    ctx.frame(&mut screen, &mut pane);
    assert!(pane.pdf.view.y > before);
    assert_eq!(pane.pdf.zoom(), 8.);
    wait_rendered(&mut ctx, &mut screen, &mut pane);
}

#[test]
#[ignore = "requires the packaged PDFium DLL next to the test executable"]
fn selects_pdf_text_copies_and_preserves_the_zoom_anchor() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("读取测试.pdf");
    write_fixture(&path);
    let mut pane = Pane {
        pdf: PdfView::default(),
        path,
    };
    let mut ctx = Context::new(Theme::light());
    let mut screen = Offscreen::new(760.0, 580.0, 1.0).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while pane.pdf.text_at(0).is_none() {
        ctx.frame(&mut screen, &mut pane);
        assert!(Instant::now() < deadline, "PDF text layer did not load");
        thread::sleep(Duration::from_millis(5));
    }
    ctx.frame(&mut screen, &mut pane);
    let rect = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    let point = |bounds: TextBounds, part: f32| {
        (
            rect.x + (bounds.left + part * (bounds.right - bounds.left)) * rect.w,
            rect.y + (bounds.top + bounds.bottom) * 0.5 * rect.h,
        )
    };
    let layer = pane.pdf.text_at(0).unwrap();
    let start = point(layer.rectangles(0..1).next().unwrap(), 0.25);
    let stop = point(layer.rectangles(7..8).next().unwrap(), 0.75);
    ctx.input.pointer = Some(start);
    ctx.input.pressed = true;
    ctx.input.down = true;
    ctx.frame(&mut screen, &mut pane);
    ctx.input.pointer = Some(stop);
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.frame(&mut screen, &mut pane);

    ctx.input.keys.push(Key::Copy);
    ctx.frame(&mut screen, &mut pane);
    loop {
        let output = ctx.frame(&mut screen, &mut pane);
        if let Some(copied) = output.clipboard {
            assert_eq!(copied, "Page 001");
            break;
        }
        assert!(Instant::now() < deadline, "selected text was not copied");
        thread::sleep(Duration::from_millis(5));
    }

    let at = (368.0, 273.0);
    let before = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    ctx.input.pointer = Some(at);
    ctx.input.command = true;
    ctx.input.scroll_notches = true;
    ctx.input.scroll = -140.0;
    ctx.frame(&mut screen, &mut pane);
    let after = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    assert!((after.w / before.w - 1.2).abs() < 0.001);
    assert!(((at.0 - before.x) / before.w - (at.0 - after.x) / after.w).abs() < 0.003);
    assert!(((at.1 - before.y) / before.h - (at.1 - after.y) / after.h).abs() < 0.003);

    ctx.input.command = false;
    ctx.input.pointer = None;
    ctx.input.pinch = Some(cpui::Pinch {
        factor: 1.5,
        center: at,
    });
    ctx.frame(&mut screen, &mut pane);
    let pinched = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    assert!((pinched.w / after.w - 1.5).abs() < 0.001);
    assert!(((at.0 - after.x) / after.w - (at.0 - pinched.x) / pinched.w).abs() < 0.003);
    assert!(((at.1 - after.y) / after.h - (at.1 - pinched.y) / pinched.h).abs() < 0.003);
    ctx.input.pointer = Some(at);
    for (key, expected) in [('0', 1.), ('=', 1.2), ('-', 1.)] {
        ctx.input.shortcuts.push(Shortcut::command(key));
        ctx.frame(&mut screen, &mut pane);
        ctx.frame(&mut screen, &mut pane);
        assert!((pane.pdf.zoom() - expected).abs() < 0.001);
    }
    let after = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);

    pane.pdf.suspend();
    assert!(pane.pdf.layout.is_none() && pane.pdf.bitmaps.is_empty() && pane.pdf.text.is_empty());
    while pane.pdf.layout.is_none() {
        ctx.frame(&mut screen, &mut pane);
        assert!(Instant::now() < deadline, "suspended PDF did not reopen");
        thread::sleep(Duration::from_millis(5));
    }
    let resumed = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    assert_eq!(resumed, after);

    ctx.input.command = false;
    ctx.input.scroll = 64_000.0;
    ctx.frame(&mut screen, &mut pane);
    let count = pane.pdf.layout.as_ref().unwrap().count;
    assert_eq!(pane.pdf.page, count - 1);
    while !pane
        .pdf
        .bitmaps
        .iter()
        .any(|page| page.request.index == count - 1 && page.pixels.is_ok())
    {
        ctx.frame(&mut screen, &mut pane);
        assert!(
            Instant::now() < deadline,
            "rapid scroll did not render the final page"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn write_fixture(path: &Path) {
    let line = "BT /F1 18 Tf 32 345 Td (Page 001: dependable PDF text) Tj ET\n";
    let stream = format!("<< /Length {} >>\nstream\n{line}endstream", line.len());
    let pages = 14;
    let kids = (5..5 + pages)
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
        stream,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 420] /Resources << /Font << /F1 4 0 R >> >> /Contents 3 0 R >>";
    let mut bytes = Vec::from(b"%PDF-1.4\n".as_slice());
    let mut offsets = Vec::new();
    for (index, contents) in objects
        .iter()
        .map(String::as_str)
        .chain(std::iter::repeat_n(page, pages))
        .enumerate()
    {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{contents}\nendobj", index + 1).unwrap();
    }
    let start = bytes.len();
    let count = offsets.len() + 1;
    writeln!(bytes, "xref\n0 {count}\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        bytes,
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
    )
    .unwrap();
    std::fs::write(path, bytes).unwrap();
}
