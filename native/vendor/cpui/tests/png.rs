//! `Bitmap::from_png` converts every color type and depth to 8-bit RGBA. Needs `png`.
#![cfg(feature = "png")]

use cpui::Bitmap;
use png::{BitDepth, ColorType, Encoder};

fn encode(
    w: u32,
    h: u32,
    color: ColorType,
    depth: BitDepth,
    data: &[u8],
    palette: &[u8],
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, w, h);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if !palette.is_empty() {
        encoder.set_palette(palette.to_vec());
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn every_color_type_decodes_to_the_right_size() {
    let cases: [(ColorType, BitDepth, Vec<u8>, Vec<u8>); 5] = [
        (
            ColorType::Rgba,
            BitDepth::Eight,
            vec![1, 2, 3, 4, 5, 6, 7, 8],
            vec![],
        ),
        (
            ColorType::Rgb,
            BitDepth::Eight,
            vec![1, 2, 3, 4, 5, 6],
            vec![],
        ),
        (ColorType::Grayscale, BitDepth::Eight, vec![9, 200], vec![]),
        (
            ColorType::GrayscaleAlpha,
            BitDepth::Eight,
            vec![9, 128, 200, 255],
            vec![],
        ),
        (
            ColorType::Indexed,
            BitDepth::Eight,
            vec![0, 1],
            vec![255, 0, 0, 0, 0, 255],
        ),
    ];
    for (color, depth, data, palette) in cases {
        let png = encode(2, 1, color, depth, &data, &palette);
        let bitmap = Bitmap::from_png(&png).unwrap_or_else(|e| panic!("{color:?}: {e}"));
        assert_eq!(bitmap.size(), (2, 1), "{color:?}");
    }
}

#[test]
fn sixteen_bit_images_are_reduced_to_eight_bits() {
    let data = [0xff, 0xff, 0x00, 0x00, 0x80, 0x00, 0xff, 0xff];
    let png = encode(1, 1, ColorType::Rgba, BitDepth::Sixteen, &data, &[]);
    assert_eq!(Bitmap::from_png(&png).unwrap().size(), (1, 1));
}

#[test]
fn equal_pixels_from_different_color_types_give_equal_bitmaps() {
    let gray = encode(2, 1, ColorType::Grayscale, BitDepth::Eight, &[10, 20], &[]);
    let rgba = encode(
        2,
        1,
        ColorType::Rgba,
        BitDepth::Eight,
        &[10, 10, 10, 255, 20, 20, 20, 255],
        &[],
    );
    let rgb = encode(
        2,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[10, 10, 10, 20, 20, 20],
        &[],
    );
    let palette = encode(
        2,
        1,
        ColorType::Indexed,
        BitDepth::Eight,
        &[0, 1],
        &[10, 10, 10, 20, 20, 20],
    );
    let expected = Bitmap::from_rgba(2, 1, vec![10, 10, 10, 255, 20, 20, 20, 255]).unwrap();
    for (name, png) in [
        ("gray", gray),
        ("rgba", rgba),
        ("rgb", rgb),
        ("palette", palette),
    ] {
        assert_eq!(Bitmap::from_png(&png).unwrap(), expected, "{name}");
    }
}

#[test]
fn broken_data_is_an_error() {
    let png = encode(
        2,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[1, 2, 3, 4, 5, 6],
        &[],
    );
    assert!(Bitmap::from_png(&png[..png.len() / 2]).is_err());
    let message = Bitmap::from_png(b"GIF89a").unwrap_err().to_string();
    assert!(message.starts_with("cannot decode the image"), "{message}");
}
