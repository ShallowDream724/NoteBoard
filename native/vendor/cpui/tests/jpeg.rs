//! `Bitmap::from_jpeg` decodes to 8-bit RGBA. Needs the `jpeg` feature.
#![cfg(feature = "jpeg")]

mod common;

use common::Driver;
use cpui::{App, Bitmap, Ui};

struct Show(Bitmap);

impl App for Show {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.image(&self.0).size(16, 16);
    }
}

/// 8 × 8 pure red, quality 90.
const RED: &[u8] = include_bytes!("fixtures/red.jpg");

#[test]
fn a_jpeg_decodes_to_its_size_and_colors() {
    let bitmap = Bitmap::from_jpeg(RED).unwrap();
    assert_eq!(bitmap.size(), (8, 8));
    // Lossy compression keeps it near pure red.
    let mut d = Driver::with_size(Show(bitmap), 16.0, 16.0);
    d.frame();
    let image = d.r.snapshot();
    let p = image.pixels[8 * image.width as usize + 8];
    let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
    assert!(r > 240 && g < 16 && b < 16, "({r}, {g}, {b})");
}

#[test]
fn invalid_data_is_an_error() {
    assert!(Bitmap::from_jpeg(b"not a jpeg").is_err());
    assert!(Bitmap::from_jpeg(&RED[..RED.len() / 2]).is_err());
    let error = Bitmap::from_jpeg(&[]).unwrap_err();
    assert!(error.to_string().starts_with("cannot decode the image"));
}
