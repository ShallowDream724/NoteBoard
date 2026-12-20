use cpui::Offscreen;
use std::path::PathBuf;

pub(crate) fn snapshot(target: &Offscreen, name: &str) {
    if let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") {
        save_snapshot(target, PathBuf::from(dir), name);
    }
}

pub(crate) fn save_snapshot(target: &Offscreen, directory: PathBuf, name: &str) {
    std::fs::create_dir_all(&directory).unwrap();
    let frame = target.snapshot();
    let rgba = frame
        .pixels
        .iter()
        .flat_map(|pixel| {
            let [a, r, g, b] = pixel.to_be_bytes();
            [r, g, b, a]
        })
        .collect();
    image::RgbaImage::from_raw(frame.width, frame.height, rgba)
        .unwrap()
        .save(directory.join(name))
        .unwrap();
}
