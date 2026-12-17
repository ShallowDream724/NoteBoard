#![cfg(windows)]

use noteboard_preview::{
    pages::{PageEvent, PageReader, PageRequest, TextPosition},
    pdf::{PageRaster, PdfFile},
};
use std::{
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

fn fixture(path: &Path, pages: usize) {
    let font = 3 + pages * 2;
    let kids = (0..pages)
        .map(|index| format!("{} 0 R", 3 + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
    ];
    for index in 0..pages {
        let paper = if index % 2 == 0 {
            "/MediaBox [0 0 300 400]"
        } else {
            "/MediaBox [0 0 400 200] /CropBox [20 10 380 190] /Rotate 90"
        };
        let stream_id = 4 + index * 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R {paper} /Resources << /Font << /F1 {font} 0 R >> >> /Contents {stream_id} 0 R >>"
        ));
        let line = format!(
            ".9 .1 .1 rg BT /F1 20 Tf 60 120 Td (Page {:03} test) Tj ET\n",
            index + 1
        );
        objects.push(format!(
            "<< /Length {} >>\nstream\n{line}endstream",
            line.len()
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());
    let mut bytes = Vec::from(b"%PDF-1.4\n".as_slice());
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let cross_reference = bytes.len();
    let count = offsets.len() + 1;
    writeln!(bytes, "xref\n0 {count}\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        bytes,
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{cross_reference}\n%%EOF",
    )
    .unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
#[ignore = "requires the packaged PDFium DLL next to the test executable"]
fn cropped_rotated_page_text_aligns_to_the_rendered_ink() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("混合 尺寸.pdf");
    fixture(&path, 2);
    let pdf = PdfFile::open(&path).unwrap();
    assert!(pdf.selection_allowed());
    let first = pdf.page_size(0).unwrap();
    assert_eq!((first.width, first.height), (300.0, 400.0));
    let rotated = pdf.page_size(1).unwrap();
    assert_eq!((rotated.width, rotated.height), (180.0, 360.0));

    let pixels = pdf.render(1, 360).unwrap();
    assert_eq!((pixels.width, pixels.height), (360, 720));
    let text = pdf.text(1).unwrap();
    assert_eq!(text.extract(0..text.len()), "Page 002 test");
    let bounds = text.rectangles(0..1).next().unwrap();
    let left = (bounds.left * pixels.width as f32).floor() as u32;
    let top = (bounds.top * pixels.height as f32).floor() as u32;
    let right = (bounds.right * pixels.width as f32).ceil() as u32;
    let bottom = (bounds.bottom * pixels.height as f32).ceil() as u32;
    let has_ink = (top..bottom).any(|y| {
        (left..right).any(|x| {
            let index = (4 * (y * pixels.width + x)) as usize;
            let color = &pixels.rgba[index..index + 4];
            color[0] > 150 && color[1] < 100 && color[2] < 100 && color[3] == 255
        })
    });
    assert!(has_ink, "{bounds:?} should overlap the rotated text");
}

#[test]
#[ignore = "requires the packaged PDFium DLL next to the test executable"]
fn zoomed_tile_renders_document_ink_at_a_nonzero_offset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("局部放大.pdf");
    fixture(&path, 1);
    let reader = PageReader::start(path, || {}).unwrap();
    wait_for(&reader, |event| matches!(event, PageEvent::Opened { .. }));
    // At 51.2 pixels per point, the first glyph starts at (3072, 14336).
    let request = PageRequest {
        index: 0,
        raster: PageRaster {
            page_width: 15360,
            page_height: 20480,
            x: 3072,
            y: 13568,
            width: 768,
            height: 768,
        },
    };
    reader.request(&[request], &[]);
    let event = wait_for(&reader, |event| matches!(event, PageEvent::Page { .. }));
    let PageEvent::Page {
        bitmap: Ok(bitmap), ..
    } = event
    else {
        panic!("tile failed")
    };
    assert_eq!((bitmap.width, bitmap.height), (768, 768));
    let ink = bitmap
        .rgba
        .chunks_exact(4)
        .filter(|p| p[0] > 150 && p[1] < 100)
        .count();
    assert!(
        (10_000..400_000).contains(&ink),
        "unexpected zoomed ink area {ink}"
    );
}

#[test]
#[ignore = "requires the packaged PDFium DLL next to the test executable"]
fn rapid_requests_follow_the_viewport_and_copy_across_pages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("快速翻页.pdf");
    fixture(&path, 70);
    let reader = PageReader::start(path, || {}).unwrap();
    let opened = wait_for(&reader, |event| matches!(event, PageEvent::Opened { .. }));
    assert!(matches!(
        opened,
        PageEvent::Opened {
            count: 70,
            selection_allowed: true,
            ..
        }
    ));

    let old: Vec<_> = (0..30)
        .map(|index| PageRequest {
            index,
            raster: PageRaster::full(300, 400),
        })
        .collect();
    reader.request(&old, &[0, 1]);
    let target = PageRequest {
        index: 62,
        raster: PageRaster::full(180, 240),
    };
    reader.request(&[target], &[62]);
    let mut obsolete = 0;
    let page = wait_for(&reader, |event| {
        if let PageEvent::Page { request, .. } = event {
            if *request == target {
                return true;
            }
            obsolete += 1;
        }
        false
    });
    assert!(
        obsolete <= 1,
        "only the in-flight obsolete render may finish"
    );
    assert!(matches!(page, PageEvent::Page { bitmap: Ok(_), .. }));
    let text = wait_for(&reader, |event| matches!(event, PageEvent::Text(62, _)));
    let PageEvent::Text(_, Ok(text)) = text else {
        panic!("page text missing");
    };
    assert_eq!(text.extract(0..text.len()), "Page 063 test");

    let start = TextPosition {
        page: 62,
        offset: 9,
    };
    let end = TextPosition {
        page: 63,
        offset: 8,
    };
    reader.copy(end, start);
    let copied = wait_for(&reader, |event| matches!(event, PageEvent::Copied(_)));
    let PageEvent::Copied(Ok(copied)) = copied else {
        panic!("copy failed");
    };
    assert_eq!(copied, "test\nPage 064");
}

fn wait_for(reader: &PageReader, mut ready: impl FnMut(&PageEvent) -> bool) -> PageEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(event) = reader.events().find(|event| ready(event)) {
            return event;
        }
        assert!(
            Instant::now() < deadline,
            "PDF worker did not deliver the requested event"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
