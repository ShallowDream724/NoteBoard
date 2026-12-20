use std::borrow::Cow;
use std::sync::OnceLock;

use cpui::Bitmap;

include!(concat!(env!("OUT_DIR"), "/file_icons.rs"));

struct FileIcon {
    png: [&'static [u8]; 2],
    bitmaps: [OnceLock<Bitmap>; 2],
}

impl FileIcon {
    const fn new(png: [&'static [u8]; 2]) -> Self {
        Self {
            png,
            bitmaps: [OnceLock::new(), OnceLock::new()],
        }
    }

    fn bitmap(&self, dark: bool) -> &Bitmap {
        let theme = usize::from(dark);
        self.bitmaps[theme]
            .get_or_init(|| Bitmap::from_png(self.png[theme]).expect("built-in file icon PNG"))
    }
}

pub(crate) fn bitmap(path: &str, is_dir: bool, is_open: bool, dark: bool) -> &'static Bitmap {
    ICONS[resolve(path, is_dir, is_open)].bitmap(dark)
}

pub(crate) fn detail(path: &str, dark: bool) -> &'static Bitmap {
    DETAIL_ICONS[resolve(path, false, false)].bitmap(dark)
}

pub(crate) fn logo() -> &'static Bitmap {
    static LOGO: OnceLock<Bitmap> = OnceLock::new();
    LOGO.get_or_init(|| {
        let image = image::load_from_memory_with_format(
            include_bytes!("../../../../public/logo.ico"),
            image::ImageFormat::Ico,
        )
        .expect("built-in NoteBoard logo")
        .into_rgba8();
        Bitmap::from_rgba(image.width(), image.height(), image.into_raw())
            .expect("built-in NoteBoard logo dimensions")
    })
}

fn resolve(path: &str, is_dir: bool, is_open: bool) -> usize {
    if is_dir {
        return if is_open {
            OPEN_FOLDER_ICON
        } else {
            FOLDER_ICON
        };
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = if name.chars().any(char::is_uppercase) {
        Cow::Owned(name.to_lowercase())
    } else {
        Cow::Borrowed(name)
    };
    lookup(FILENAMES, &name)
        .or_else(|| {
            PREFIXES
                .iter()
                .find_map(|(prefix, index)| name.starts_with(prefix).then_some(*index))
        })
        .or_else(|| {
            SUFFIXES
                .iter()
                .find_map(|(suffix, index)| name.ends_with(suffix).then_some(*index))
        })
        .or_else(|| {
            name.rsplit_once('.')
                .and_then(|(_, extension)| lookup(EXTENSIONS, extension))
        })
        .unwrap_or(DEFAULT_ICON)
}

fn lookup(table: &[(&str, usize)], name: &str) -> Option<usize> {
    table
        .binary_search_by_key(&name, |(key, _)| *key)
        .ok()
        .map(|index| table[index].1)
}
