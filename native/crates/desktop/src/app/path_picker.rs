use super::home::local_path;
use cpui::Waker;
use noteboard_workspace::{DirectoryEntry, list_directory_with_hidden};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

#[derive(Default)]
pub(crate) struct Picker {
    pub input: String,
    pub focus: bool,
    pub error: Option<String>,
    pub browser: Option<Browser>,
    pub locations: Vec<(String, PathBuf)>,
    pending: Option<Receiver<Result<Destination, String>>>,
}

pub(crate) enum Request {
    Open(String),
    Browse {
        input: String,
        root: Option<PathBuf>,
    },
    Go(String),
    Enter(PathBuf),
}

enum Destination {
    Open(PathBuf),
    List(Browser),
}

impl Picker {
    pub fn new() -> Self {
        Self {
            focus: true,
            ..Default::default()
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn request(&mut self, request: Request, hidden: bool, waker: Waker) {
        // A slow network share must not hold up document saves or the UI.
        // Replacing/dropping this receiver invalidates all earlier replies.
        let (send, receive) = channel();
        self.pending = Some(receive);
        self.error = None;
        std::thread::spawn(move || {
            if send.send(resolve(request, hidden)).is_ok() {
                waker.wake();
            }
        });
    }

    pub fn poll(&mut self) -> Option<PathBuf> {
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("无法读取路径，请重试。".into()),
        };
        self.pending = None;
        match result {
            Ok(Destination::Open(path)) => return Some(path),
            Ok(Destination::List(browser)) => {
                if self.locations.is_empty() {
                    self.locations = locations();
                }
                self.browser = Some(browser);
            }
            Err(error) => self.error = Some(error),
        }
        self.focus = true;
        None
    }
}

fn resolve(request: Request, hidden: bool) -> Result<Destination, String> {
    let directory = match request {
        Request::Browse { input, root } => local_path(&input)
            .and_then(|path| {
                if path.is_dir() {
                    Some(path)
                } else {
                    path.parent().filter(|p| p.is_dir()).map(ToOwned::to_owned)
                }
            })
            .or_else(|| root.filter(|root| root.is_dir()))
            .or_else(std::env::home_dir)
            .or_else(|| std::env::current_dir().ok())
            .ok_or("请输入要浏览的目录。")?,
        Request::Enter(path) => path,
        Request::Open(ref value) | Request::Go(ref value) => {
            let path = local_path(value).ok_or("请输入完整的文件或文件夹路径。")?;
            let info = path
                .metadata()
                .map_err(|_| "找不到此文件或文件夹，请检查路径。")?;
            if info.is_file() || (info.is_dir() && matches!(request, Request::Open(_))) {
                return Ok(Destination::Open(path));
            }
            if !info.is_dir() {
                return Err("请选择文件或文件夹。".into());
            }
            path
        }
    };
    let entries = list_directory_with_hidden(&directory, hidden)
        .map_err(|err| format!("无法读取文件夹：{err}"))?;
    Ok(Destination::List(Browser {
        address: directory.to_string_lossy().into_owned(),
        directory,
        visible: (0..entries.len()).collect(),
        entries,
        ..Default::default()
    }))
}

#[derive(Default)]
pub(crate) struct Browser {
    pub directory: PathBuf,
    pub address: String,
    pub query: String,
    pub entries: Vec<DirectoryEntry>,
    pub visible: Vec<usize>,
    // Selection and anchor are positions in the filtered view. Reset both
    // when filtering, so hidden items can never be opened by accident.
    pub selected: BTreeSet<usize>,
    pub cursor: Option<usize>,
    anchor: Option<usize>,
}

impl Browser {
    pub fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| query.is_empty() || e.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
    }

    pub fn select(&mut self, row: usize, toggle: bool, range: bool) {
        self.cursor = Some(row);
        if !toggle {
            self.selected.clear();
        }
        if range && let Some(anchor) = self.anchor {
            self.selected.extend(anchor.min(row)..=anchor.max(row));
        } else {
            if !self.selected.remove(&row) {
                self.selected.insert(row);
            }
            self.anchor = Some(row);
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        if self.selected.is_empty() {
            return vec![self.directory.clone()];
        }
        self.selected
            .iter()
            .map(|&row| self.entries[self.visible[row]].path.clone())
            .collect()
    }
}

fn locations() -> Vec<(String, PathBuf)> {
    let mut locations = Vec::new();
    if let Some(home) = std::env::home_dir() {
        locations.push(("个人文件夹".into(), home.clone()));
        #[cfg(not(windows))]
        for (name, folder) in [
            ("桌面", "Desktop"),
            ("文档", "Documents"),
            ("下载", "Downloads"),
        ] {
            locations.push((name.into(), home.join(folder)));
        }
    }
    #[cfg(not(windows))]
    locations.push(("根目录".into(), PathBuf::from("/")));
    #[cfg(windows)]
    {
        use ::windows::Win32::{
            Storage::FileSystem::GetLogicalDrives,
            System::Com::CoTaskMemFree,
            UI::Shell::{
                FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DONT_VERIFY,
                SHGetKnownFolderPath,
            },
        };
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        for (label, id) in [
            ("桌面", FOLDERID_Desktop),
            ("文档", FOLDERID_Documents),
            ("下载", FOLDERID_Downloads),
        ] {
            // SAFETY: shell-allocated UTF-16 is copied before release. Do not
            // probe redirected directories, network shares or removable media.
            unsafe {
                if let Ok(name) = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None) {
                    let path = OsString::from_wide(name.as_wide());
                    CoTaskMemFree(Some(name.0.cast()));
                    locations.push((label.into(), path.into()));
                }
            }
        }
        // SAFETY: this only reads the logical drive bitmask.
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26 {
            if mask & (1 << i) != 0 {
                let letter = char::from(b'A' + i);
                locations.push((format!("{letter}:"), PathBuf::from(format!("{letter}:\\"))));
            }
        }
    }
    locations
}
