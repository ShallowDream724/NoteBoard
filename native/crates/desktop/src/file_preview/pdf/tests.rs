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
            TOOLBAR_HEIGHT + rect.y + (bounds.top + bounds.bottom) * 0.5 * rect.h,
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
    ctx.input.pointer = Some((at.0, at.1 + TOOLBAR_HEIGHT));
    ctx.input.command = true;
    ctx.input.scroll = -120.0;
    ctx.frame(&mut screen, &mut pane);
    let after = pane.pdf.view.rect(pane.pdf.layout.as_ref().unwrap(), 0);
    assert!(after.w > before.w);
    assert!(((at.0 - before.x) / before.w - (at.0 - after.x) / after.w).abs() < 0.003);
    assert!(((at.1 - before.y) / before.h - (at.1 - after.y) / after.h).abs() < 0.003);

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
