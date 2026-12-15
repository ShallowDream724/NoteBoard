//! Windows lacks stock cursors for panning and zooming.

use cpui::CursorIcon;

const OPEN_HAND: &str = r#"<path d="
    M11 26.5 C10.8 24.6 9.1 23.6 7.5 21.6 L3.8 16.8
    C2 14.4 4.4 12.4 6.5 14 L9.7 16.7
    L7.2 7.9 C6.4 5.1 10.1 4 11 6.6 L13.3 13
    V5 C13.3 2.1 17.4 2 17.4 5 V12.4
    L19.4 6 C20.3 3.3 24.1 4.5 23.3 7.2 L21.5 14.2
    L24.5 9.9 C26 7.8 29.1 9.6 27.9 12 L25.4 17.6
    C24.6 19.5 25.3 21.2 22.9 24.4 Q22 25.6 22 26.5
    Q22 27.5 21 27.5 H12 Q11 27.5 11 26.5 Z"/>"#;

const CLOSED_HAND: &str = r#"<path d="
    M11 26.5 C10.8 24.7 9.4 24.2 7.6 21.7 L5.3 18.3
    C3.7 15.8 6.1 13.8 8.3 15.5 L9.6 16.6
    L8.4 12.6 C7.5 9.1 12 8.4 12.6 11.3 L13 13.5
    L12.6 10.4 C12.2 7.2 16.9 6.9 17 10 V13
    V10.9 C17.1 7.8 21.6 8 21.4 11.3 L21.1 14.1
    L21.4 12.9 C22 10.2 26.1 10.6 25.6 14 L25 19.3
    C24.8 21.7 24.2 22.8 22.9 24.4 Q22 25.6 22 26.5
    Q22 27.5 21 27.5 H12 Q11 27.5 11 26.5 Z"/>"#;

const LENS: &str = r#"
    <path d="M18 18 L26 26" stroke-width="5.5"/>
    <path d="M18 18 L26 26" stroke="white" stroke-width="2.3"/>
    <circle cx="12" cy="12" r="8.2"/>
    <path d="M8 12 H16" stroke-width="2"/>"#;

pub(crate) fn image(icon: CursorIcon, side: u16) -> Option<(Vec<u8>, u16, u16)> {
    // Keep the palm stationary as the fingers close. Both zoom tools target the lens center.
    let (shape, x, y) = match icon {
        CursorIcon::Grab => (OPEN_HAND, 16, 17),
        CursorIcon::Grabbing => (CLOSED_HAND, 16, 17),
        CursorIcon::ZoomIn | CursorIcon::ZoomOut => (LENS, 12, 12),
        _ => return None,
    };
    let plus = if icon == CursorIcon::ZoomIn {
        r#"<path d="M12 8 V16" stroke-width="2"/>"#
    } else {
        ""
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}" viewBox="0 0 32 32"
            fill="white" stroke="black" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round">
            {shape}{plus}</svg>"#
    );
    let raster = noteboard_render::rasterize_svg(svg).ok()?;
    if raster.width != u32::from(side) || raster.height != u32::from(side) {
        return None;
    }
    let hotspot = |value: u32| (value * u32::from(side) / 32) as u16;
    Some((raster.rgba, hotspot(x), hotspot(y)))
}

#[test]
fn custom_cursor_images() {
    use CursorIcon::{Grab, Grabbing, ZoomIn, ZoomOut};

    assert!(image(CursorIcon::Pointer, 32).is_none());
    let mut preview = image::RgbaImage::new(256, 64);
    for (index, icon) in [Grab, Grabbing, ZoomIn, ZoomOut].into_iter().enumerate() {
        for side in [32, 48, 64] {
            let (rgba, x, y) = image(icon, side).unwrap();
            let size = u32::from(side);
            let bitmap = image::RgbaImage::from_raw(size, size, rgba).unwrap();
            assert_eq!(bitmap.get_pixel(u32::from(x), u32::from(y))[3], 255);
            assert_eq!(bitmap.get_pixel(0, 0)[3], 0);
            if side == 64 {
                image::imageops::replace(&mut preview, &bitmap, index as i64 * 64, 0);
            }
        }
    }
    if let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        preview
            .save(std::path::PathBuf::from(dir).join("windows-cursors.png"))
            .unwrap();
    }
}
