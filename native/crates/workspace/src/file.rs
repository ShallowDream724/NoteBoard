use crate::{Encoding, read, text_codec};
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

mod rope;
pub use rope::open_text_rope;

/// Holds the version actually opened. Text and undo history belong to the editor.
#[derive(Debug, Clone)]
pub struct TextFile {
    pub path: PathBuf,
    encoding: Encoding,
    expected: DiskVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiskVersion {
    size: u64,
    sha256: [u8; 32],
}

impl DiskVersion {
    fn of(bom: &[u8], body: &[u8]) -> Self {
        let digest = Sha256::new().chain_update(bom).chain_update(body);
        Self {
            size: (bom.len() + body.len()) as u64,
            sha256: digest.finalize().into(),
        }
    }

    fn matches(&self, mut file: &File) -> io::Result<bool> {
        if file.metadata()?.len() != self.size {
            return Ok(false);
        }
        let mut digest = Sha256::new();
        let bytes = io::copy(
            &mut Read::take(&mut file, self.size.saturating_add(1)),
            &mut digest,
        )?;
        let sha256: [u8; 32] = digest.finalize().into();
        Ok(bytes == self.size && sha256 == self.sha256)
    }
}

pub fn file_key(path: &Path) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}

fn target_key(path: &Path) -> io::Result<PathBuf> {
    match file_key(path) {
        Ok(canonical) => Ok(canonical),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let path = std::path::absolute(path)?;
            let parent = path.parent().ok_or(e)?;
            let name = path.file_name().ok_or_else(|| io::Error::other("文件名为空。"))?;
            Ok(file_key(parent)?.join(name))
        }
        Err(e) => Err(e),
    }
}

pub fn open_text(path: &Path) -> io::Result<(TextFile, String)> {
    open(path, None)
}

pub fn open_text_with_encoding(path: &Path, encoding: Encoding) -> io::Result<(TextFile, String)> {
    open(path, Some(encoding))
}

fn open(path: &Path, encoding: Option<Encoding>) -> io::Result<(TextFile, String)> {
    let path = file_key(path)?;
    open_canonical_text(path, encoding, None)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

pub fn open_text_bounded(
    path: &Path,
    encoding: Option<Encoding>,
    limit: Option<u64>,
) -> Result<(TextFile, String), read::FileReadError> {
    let path = file_key(path).map_err(|error| read::FileReadError::Io(error.to_string()))?;
    open_canonical_text(path, encoding, limit)
}

fn open_canonical_text(
    path: PathBuf,
    encoding: Option<Encoding>,
    limit: Option<u64>,
) -> Result<(TextFile, String), read::FileReadError> {
    let (file, expected) =
        read::read_with_inspection(&path, limit, encoding, |raw| DiskVersion::of(&[], raw))?;
    Ok((
        TextFile {
            path,
            encoding: file.encoding,
            expected,
        },
        file.content,
    ))
}

impl TextFile {
    pub fn raw_len(&self) -> u64 {
        self.expected.size
    }

    pub fn encoding_label(&self) -> &'static str {
        self.encoding.label()
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Test file identity and the raw bytes captured at open or at a successful save.
    pub fn same_saved_version(&self, current: &Self) -> bool {
        self.path == current.path && self.expected == current.expected
    }

    /// Read the exact version captured at open or by a successful write.
    pub fn read_saved_text(&self) -> io::Result<String> {
        let (snapshot, text) = open(&self.path, Some(self.encoding))?;
        if snapshot.expected != self.expected {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "原生文档已在磁盘上发生变化，请重新读取后再保存。",
            ));
        }
        Ok(text)
    }

    pub(crate) fn matches_raw_version(&self, size: u64, hash: &str) -> bool {
        self.expected.size == size
            && self.expected.sha256.iter().copied().enumerate().all(|(i, byte)| {
                u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).ok() == Some(byte)
            })
    }

    pub(crate) fn from_committed(path: PathBuf, encoding: Encoding, size: u64, hash: &str) -> Self {
        let mut sha256 = [0; 32];
        for (i, byte) in sha256.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).expect("journal SHA-256");
        }
        Self {
            path: dunce::simplified(&path).to_owned(),
            encoding,
            expected: DiskVersion { size, sha256 },
        }
    }

    /// Publishes a new UTF-8 document once; never overwrites an existing file.
    pub fn create_new(path: &Path, text: &str) -> io::Result<Self> {
        Self::create_new_as_encoding(path, text, Encoding::Utf8)
    }

    pub fn create_new_as_encoding(path: &Path, text: &str, encoding: Encoding) -> io::Result<Self> {
        let absolute = target_key(path)?;
        let body = text_codec::encode_body(text, encoding).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, format!("{} 无法无损保存部分字符。", encoding.label()))
        })?;
        let bom = encoding.bom();
        let tmp = prepare(&absolute, bom, &body)?;
        tmp.persist_noclobber(&absolute).map_err(|e| e.error)?;
        Ok(Self {
            path: absolute,
            expected: DiskVersion::of(bom, &body),
            encoding,
        })
    }

    /// Keep all line endings as supplied. A format conversion is a separate edit.
    pub fn save(&mut self, text: &str) -> io::Result<()> {
        self.save_as_encoding(text, self.encoding)
    }

    pub fn save_as_encoding(&mut self, text: &str, encoding: Encoding) -> io::Result<()> {
        let body = text_codec::encode_body(text, encoding).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} 无法无损保存部分字符。", encoding.label()),
            )
        })?;
        let bom = encoding.bom();
        let next = DiskVersion::of(bom, &body);
        let staged = if next == self.expected {
            None
        } else {
            Some(prepare(&self.path, bom, &body)?)
        };
        #[cfg(windows)]
        let _writer = writer_lock::WriterGuard::acquire(&self.path)?;
        let current = Handle::from_file(File::open(&self.path)?)?;
        let fd = current.as_file();
        fd.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => {
                io::Error::new(io::ErrorKind::WouldBlock, "文件正在被其他程序写入。")
            }
            TryLockError::Error(error) => error,
        })?;
        if !self.expected.matches(fd)? || current != Handle::from_path(&self.path)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "文件已在磁盘上发生变化，请检查磁盘版本。",
            ));
        }
        if let Some(tmp) = staged {
            let permissions = fd.metadata()?.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "文件是只读的。",
                ));
            }
            tmp.as_file()
                .set_permissions(permissions)
                .map_err(|e| io::Error::new(e.kind(), format!("无法保留文件权限：{e}")))?;
            // Windows prohibits replacing the destination while our own data handle is open.
            // The path mutex spans both validation and rename, including in another NoteBoard process.
            #[cfg(windows)]
            drop(current);
            crate::fsops::guarded_rename::persist_document(tmp.into_temp_path(), &self.path).map_err(|error| {
                io::Error::new(error.kind(), format!("无法原子替换文件：{error}"))
            })?;
        }
        self.expected = next;
        self.encoding = encoding;
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) mod writer_lock {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject},
    };

    pub struct WriterGuard(HANDLE);

    impl WriterGuard {
        pub fn acquire(path: &Path) -> io::Result<Self> {
            let path = target_key(path)?;
            let key = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
            let name: Vec<u16> = format!("Local\\NoteBoard-FileWrite-{key:x}")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let status = unsafe { WaitForSingleObject(handle, INFINITE) };
            if matches!(status, WAIT_OBJECT_0 | WAIT_ABANDONED) {
                return Ok(Self(handle));
            }
            let error = io::Error::last_os_error();
            unsafe { CloseHandle(handle) };
            Err(error)
        }
    }

    impl Drop for WriterGuard {
        fn drop(&mut self) {
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}

fn prepare(path: &Path, prefix: &[u8], bytes: &[u8]) -> io::Result<tempfile::NamedTempFile> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".nb-tmp-")
        .tempfile_in(dir)?;
    tmp.write_all(prefix)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

pub fn state_directory() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_STATE_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法定位本机状态目录。"))?;
    let path = base.join("NoteBoard").join("CPUI");
    fs::create_dir_all(&path)?;
    Ok(path)
}

pub fn write_state(path: &Path, bytes: &[u8]) -> io::Result<()> {
    prepare(path, &[], bytes)?
        .persist(path)
        .map(|_| ())
        .map_err(|e| e.error)
}
