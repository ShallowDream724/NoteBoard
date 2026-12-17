use super::{PageRaster, PageSize};
use crate::{
    Pixels,
    pdf_text::{Glyph, PageText, TextBounds},
};
use std::{
    ffi::{CString, c_char, c_double, c_int, c_uint, c_ulong, c_void},
    path::Path,
    ptr::{NonNull, null},
    sync::{Mutex, OnceLock},
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        },
    },
    core::{HSTRING, PCSTR},
};

type Handle = *mut c_void;

#[repr(C)]
struct Size {
    width: f32,
    height: f32,
}

// Function signatures match the published PDFium C headers. No PDFium handles
// cross threads, and all calls use the same lock because PDFium is not thread-safe.
macro_rules! bindings {
    ($($name:ident($($argument:ty),*) -> $result:ty;)+) => {
        #[allow(non_snake_case)]
        struct Api {
            $($name: unsafe extern "system" fn($($argument),*) -> $result,)+
        }

        impl Api {
            fn bind(module: HMODULE) -> Result<Self, String> {
                unsafe {
                    Ok(Self {
                        $($name: std::mem::transmute::<
                            unsafe extern "system" fn() -> isize,
                            unsafe extern "system" fn($($argument),*) -> $result,
                        >(GetProcAddress(
                            module, PCSTR(concat!(stringify!($name), "\0").as_ptr()),
                        ).ok_or(concat!("PDFium 缺少 ", stringify!($name)))?),)+
                    })
                }
            }
        }
    };
}

bindings! {
    FPDF_InitLibrary() -> ();
    FPDF_LoadDocument(*const c_char, *const c_char) -> Handle;
    FPDF_CloseDocument(Handle) -> ();
    FPDF_GetPageCount(Handle) -> c_int;
    FPDF_GetPageSizeByIndexF(Handle, c_int, *mut Size) -> c_int;
    FPDF_GetDocPermissions(Handle) -> c_ulong;
    FPDF_GetLastError() -> c_ulong;
    FPDF_LoadPage(Handle, c_int) -> Handle;
    FPDF_ClosePage(Handle) -> ();
    FPDFBitmap_CreateEx(c_int, c_int, c_int, Handle, c_int) -> Handle;
    FPDFBitmap_Destroy(Handle) -> ();
    FPDF_RenderPageBitmap(Handle, Handle, c_int, c_int, c_int, c_int, c_int, c_int) -> ();
    FPDF_PageToDevice(Handle, c_int, c_int, c_int, c_int, c_int, c_double, c_double, *mut c_int, *mut c_int) -> c_int;
    FPDFText_LoadPage(Handle) -> Handle;
    FPDFText_ClosePage(Handle) -> ();
    FPDFText_CountChars(Handle) -> c_int;
    FPDFText_GetUnicode(Handle, c_int) -> c_uint;
    FPDFText_GetCharBox(Handle, c_int, *mut c_double, *mut c_double, *mut c_double, *mut c_double) -> c_int;
}

const PDF_COPY_ALLOWED: c_ulong = 1 << 4;
const MAX_PAGE_GLYPHS: usize = 250_000;
const GRID: c_int = 65_536;
const BITMAP_BGRA: c_int = 4;
const RENDER_ANNOTATIONS: c_int = 0x001;
const REVERSE_BYTE_ORDER: c_int = 0x010;
const LIMITED_IMAGE_CACHE: c_int = 0x200;

static LIBRARY: OnceLock<Result<Option<Api>, String>> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

fn library() -> Result<Option<&'static Api>, String> {
    match LIBRARY.get_or_init(|| {
        let path = std::env::current_exe()
            .map_err(|error| error.to_string())?
            .with_file_name("pdfium.dll");
        match path.try_exists() {
            Ok(false) => return Ok(None),
            Err(error) => return Err(error.to_string()),
            Ok(true) => {}
        }
        let module = unsafe {
            LoadLibraryExW(
                &HSTRING::from(path.as_os_str()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|error| error.to_string())?;
        match Api::bind(module) {
            Ok(api) => {
                // Retain the module and its global initialization until the process exits.
                unsafe { (api.FPDF_InitLibrary)() };
                Ok(Some(api))
            }
            Err(error) => {
                let _ = unsafe { FreeLibrary(module) };
                Err(error)
            }
        }
    }) {
        Ok(api) => Ok(api.as_ref()),
        Err(error) => Err(error.clone()),
    }
}

struct Owned {
    pointer: NonNull<c_void>,
    release: unsafe extern "system" fn(Handle),
}

impl Owned {
    fn new(pointer: Handle, release: unsafe extern "system" fn(Handle)) -> Option<Self> {
        Some(Self {
            pointer: NonNull::new(pointer)?,
            release,
        })
    }

    fn raw(&self) -> Handle {
        self.pointer.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // Each local handle is destroyed before its enclosing PDFium lock is released.
        unsafe { (self.release)(self.raw()) };
    }
}

pub(super) struct Document {
    api: &'static Api,
    document: NonNull<c_void>,
    copy_allowed: bool,
}

impl Document {
    pub(super) fn open(path: &Path) -> Result<Option<Self>, String> {
        let Some(api) = library()? else {
            return Ok(None);
        };
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        let path = CString::new(path.to_str().ok_or("PDF 路径无法表示为 UTF-8")?)
            .map_err(|error| error.to_string())?;
        let _lock = LOCK.lock().expect("PDFium lock");
        let document = NonNull::new(unsafe { (api.FPDF_LoadDocument)(path.as_ptr(), null()) })
            .ok_or_else(|| match unsafe { (api.FPDF_GetLastError)() } {
                2 => "无法读取 PDF 文件".to_owned(),
                3 => "PDF 格式无效或文件已损坏".to_owned(),
                4 => "此 PDF 受密码保护".to_owned(),
                5 => "此 PDF 使用不支持的加密方式".to_owned(),
                error => format!("无法打开 PDF（{error}）"),
            })?;
        let permissions = unsafe { (api.FPDF_GetDocPermissions)(document.as_ptr()) };
        Ok(Some(Self {
            api,
            document,
            copy_allowed: permissions & PDF_COPY_ALLOWED != 0,
        }))
    }

    pub(super) fn len(&self) -> u32 {
        let _lock = LOCK.lock().expect("PDFium lock");
        unsafe { (self.api.FPDF_GetPageCount)(self.document.as_ptr()) }.max(0) as u32
    }

    pub(super) fn selection_allowed(&self) -> bool {
        self.copy_allowed
    }

    pub(super) fn page_size(&self, index: u32) -> Result<PageSize, String> {
        let _lock = LOCK.lock().expect("PDFium lock");
        let mut size = Size {
            width: 0.0,
            height: 0.0,
        };
        let success = unsafe {
            (self.api.FPDF_GetPageSizeByIndexF)(self.document.as_ptr(), index as c_int, &mut size)
        };
        if success == 0 {
            return Err("无法读取 PDF 页面尺寸".into());
        }
        PageSize::new(size.width, size.height)
    }

    pub(super) fn render(&self, index: u32, raster: PageRaster) -> Result<Pixels, String> {
        let _lock = LOCK.lock().expect("PDFium lock");
        let page = self.load_page(index)?;
        let (width, height) = (raster.width, raster.height);
        let stride = width as c_int * 4;
        let mut rgba = std::sync::Arc::<[u8]>::new_uninit_slice(stride as usize * height as usize);
        let buffer = std::sync::Arc::get_mut(&mut rgba).expect("new PDF bitmap");
        buffer.fill(std::mem::MaybeUninit::new(255));
        let bitmap = Owned::new(
            unsafe {
                (self.api.FPDFBitmap_CreateEx)(
                    width as c_int,
                    height as c_int,
                    BITMAP_BGRA,
                    buffer.as_mut_ptr().cast(),
                    stride,
                )
            },
            self.api.FPDFBitmap_Destroy,
        )
        .ok_or("无法分配 PDF 页面位图")?;
        unsafe {
            (self.api.FPDF_RenderPageBitmap)(
                bitmap.raw(),
                page.raw(),
                -(raster.x as c_int),
                -(raster.y as c_int),
                raster.page_width as c_int,
                raster.page_height as c_int,
                0,
                RENDER_ANNOTATIONS | REVERSE_BYTE_ORDER | LIMITED_IMAGE_CACHE,
            )
        };
        drop(bitmap);
        Ok(Pixels {
            width,
            height,
            // The entire buffer was initialized to white before rendering.
            rgba: unsafe { rgba.assume_init() },
        })
    }

    pub(super) fn text(&self, index: u32) -> Result<PageText, String> {
        if !self.copy_allowed {
            return Ok(PageText::default());
        }
        let _lock = LOCK.lock().expect("PDFium lock");
        let page = self.load_page(index)?;
        let text = Owned::new(
            unsafe { (self.api.FPDFText_LoadPage)(page.raw()) },
            self.api.FPDFText_ClosePage,
        )
        .ok_or("无法读取 PDF 文本层")?;
        let count = unsafe { (self.api.FPDFText_CountChars)(text.raw()) };
        if count < 0 || count as usize > MAX_PAGE_GLYPHS {
            return Err("PDF 页面文本层过大或无效".into());
        }
        let glyphs = (0..count)
            .map(|index| Glyph {
                character: char::from_u32(unsafe {
                    (self.api.FPDFText_GetUnicode)(text.raw(), index)
                })
                .filter(|character| {
                    !character.is_control() || matches!(character, '\t' | '\r' | '\n')
                }),
                bounds: self.glyph_bounds(page.raw(), text.raw(), index),
            })
            .collect();
        Ok(PageText { glyphs })
    }

    fn load_page(&self, index: u32) -> Result<Owned, String> {
        Owned::new(
            unsafe { (self.api.FPDF_LoadPage)(self.document.as_ptr(), index as c_int) },
            self.api.FPDF_ClosePage,
        )
        .ok_or_else(|| format!("无法读取 PDF 第 {} 页", index + 1))
    }

    fn glyph_bounds(&self, page: Handle, text: Handle, index: c_int) -> Option<TextBounds> {
        let (mut left, mut right, mut bottom, mut top) = (0.0, 0.0, 0.0, 0.0);
        let success = unsafe {
            (self.api.FPDFText_GetCharBox)(
                text,
                index,
                &mut left,
                &mut right,
                &mut bottom,
                &mut top,
            )
        };
        if success == 0 || ![left, right, bottom, top].iter().all(|v| v.is_finite()) {
            return None;
        }
        let project = |x, y| -> Option<(f32, f32)> {
            let (mut device_x, mut device_y) = (0, 0);
            let converted = unsafe {
                (self.api.FPDF_PageToDevice)(
                    page,
                    0,
                    0,
                    GRID,
                    GRID,
                    0,
                    x,
                    y,
                    &mut device_x,
                    &mut device_y,
                )
            };
            (converted != 0).then(|| {
                let normalize = |value: c_int| value.clamp(0, GRID) as f32 / GRID as f32;
                (normalize(device_x), normalize(device_y))
            })
        };
        let ((x0, y0), (x1, y1)) = (project(left, top)?, project(right, bottom)?);
        (x0 != x1 && y0 != y1).then(|| TextBounds {
            left: x0.min(x1),
            top: y0.min(y1),
            right: x0.max(x1),
            bottom: y0.max(y1),
        })
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        let _lock = LOCK.lock().expect("PDFium lock");
        unsafe { (self.api.FPDF_CloseDocument)(self.document.as_ptr()) };
    }
}
