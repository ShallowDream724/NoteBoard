use noteboard_preview::{load_image, rasterize_svg};

#[test]
fn transparent_svg_channels_are_straight_alpha() {
    let img = rasterize_svg(br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#ff0000" opacity=".5"/></svg>"##).unwrap();
    assert_eq!((img.width, img.height), (8, 8));
    assert!(
        img.rgba
            .chunks_exact(4)
            .all(|p| p[0] == 255 && p[1] == 0 && p[2] == 0 && (127..=128).contains(&p[3]))
    );
}

#[test]
fn jpeg_and_png_are_decoded_from_the_actual_file_without_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    for extension in ["png", "jpg"] {
        let path = dir.path().join(format!("样例.{extension}"));
        let img = image::RgbImage::from_pixel(24, 16, image::Rgb([30, 70, 120]));
        img.save(&path).unwrap();
        let native = load_image(&path).unwrap();
        assert_eq!(
            (native.width, native.height, native.bytes()),
            (24, 16, 24 * 16 * 4)
        );
        assert!(native.rgba[2] > native.rgba[1] && native.rgba[1] > native.rgba[0]);
    }
}

#[cfg(windows)]
#[test]
fn windows_pdf_reads_a_file_and_renders_only_the_requested_page() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("两页.pdf");
    let mut bytes = Vec::from(b"%PDF-1.4\n".as_slice());
    let mut offsets = vec![0];
    let objects: &[&str] = &[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 300 400] /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 400 200] /Contents 6 0 R >>",
        "<< /Length 26 >>\nstream\n0 1 0 rg 0 0 300 400 re f\nendstream",
        "<< /Length 26 >>\nstream\n1 0 0 rg 0 0 400 200 re f\nendstream",
    ];
    for (i, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let xref = bytes.len();
    writeln!(bytes, "xref\n0 {}\n0000000000 65535 f ", offsets.len()).unwrap();
    for off in &offsets[1..] {
        writeln!(bytes, "{off:010} 00000 n ").unwrap();
    }
    writeln!(
        bytes,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
        offsets.len()
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let pdf = noteboard_preview::pdf::PdfFile::open(&path).unwrap();
    assert_eq!(pdf.len().unwrap(), 2);
    let size = pdf.page_size(1).unwrap();
    assert!((size.width / size.height - 2.0).abs() < 0.01);
    let out = pdf.render(1, 160).unwrap();
    assert_eq!((out.width, out.height), (160, 80));
    let px = 4 * (40 * 160 + 80);
    assert!(
        out.rgba[px] > 230 && out.rgba[px + 1] < 15,
        "second page contains a red rectangle"
    );
}
