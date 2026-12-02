//! Downloads and verifies the release selected by the native update check.

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, sync::watch};
use url::Url;

use super::release::{GITHUB_REPO_URL, build_release_http_client};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const UPDATE_DIRECTORY: &str = "update-installer";
const INSTALLER_FILENAME: &str = "noteboard-update.exe";
const PARTIAL_FILENAME: &str = "noteboard-update.part";
const UPDATE_UNAVAILABLE: &str = "update_error:installer_unavailable";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Installer {
    pub(super) version: String,
    pub(super) name: String,
    pub(super) url: Url,
    pub(super) size: u64,
    sha256: String,
}

impl Installer {
    pub(super) fn from_release(
        version: &str,
        tag: &str,
        name: &str,
        url: &str,
        size: u64,
        digest: &str,
    ) -> Option<Self> {
        let sha256 = digest.strip_prefix("sha256:")?;
        if size == 0
            || sha256.len() != 64
            || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            || name != format!("NoteBoard_{version}_x64-setup.exe")
        {
            return None;
        }
        let mut expected = Url::parse(GITHUB_REPO_URL).ok()?;
        expected
            .path_segments_mut()
            .ok()?
            .extend(["releases", "download", tag, name]);
        if url != expected.as_str() {
            return None;
        }

        Some(Self {
            version: version.to_owned(),
            name: name.to_owned(),
            url: expected,
            size,
            sha256: sha256.to_ascii_lowercase(),
        })
    }

    fn open_verified(&self, path: &Path) -> Result<Option<File>, String> {
        check_cache_directories(path)?;
        let Some(metadata) = regular_file_metadata(path)? else {
            return Ok(None);
        };
        if metadata.len() != self.size {
            return Ok(None);
        }

        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            };
            options
                .share_mode(FILE_SHARE_READ.0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
        }
        let file = options.open(path).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || is_reparse_point(&metadata) || metadata.len() != self.size {
            return Ok(None);
        }

        let mut source = (&file).take(self.size.saturating_add(1));
        let mut hash = Sha256::new();
        let mut count = 0_u64;
        let mut buffer = [0; 64 * 1024];
        loop {
            let read = source
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
            count += read as u64;
        }
        Ok((count == self.size && format!("{:x}", hash.finalize()) == self.sha256).then_some(file))
    }

    fn emit_progress(&self, target: &DownloadTarget, downloaded_bytes: u64, complete: bool) {
        let percent = if complete {
            100
        } else {
            ((u128::from(downloaded_bytes) * 100 / u128::from(self.size)) as u32).min(99)
        };
        (target.progress)(DownloadProgress {
            version: self.version.clone(),
            downloaded_bytes,
            total_bytes: self.size,
            percent,
        });
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub version: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u32,
}

#[derive(Clone)]
pub struct DownloadTarget {
    directory: PathBuf,
    progress: Arc<dyn Fn(DownloadProgress) + Send + Sync>,
}

impl DownloadTarget {
    pub fn new(
        directory: PathBuf,
        progress: impl Fn(DownloadProgress) + Send + Sync + 'static,
    ) -> Self {
        Self {
            directory,
            progress: Arc::new(progress),
        }
    }
}

type PreparationResult = Result<(), String>;
type PreparationReceiver = watch::Receiver<Option<PreparationResult>>;

struct Preparation {
    installer: Installer,
    result: PreparationReceiver,
}

#[derive(Clone, PartialEq, Eq)]
struct PreparedInstaller {
    installer: Installer,
    path: PathBuf,
}

pub(crate) struct VerifiedInstaller {
    pub(crate) path: PathBuf,
    pub(crate) file: File,
}

#[derive(Default)]
struct UpdateState {
    offered: Option<Installer>,
    preparing: Option<Preparation>,
    prepared: Option<PreparedInstaller>,
}

fn update_state() -> MutexGuard<'static, UpdateState> {
    static STATE: OnceLock<Mutex<UpdateState>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap()
}

pub(super) fn offer(installer: Option<Installer>) {
    let mut state = update_state();
    if state.offered != installer {
        state.prepared = None;
        state.offered = installer;
    }
}

pub async fn prepare(app: DownloadTarget, version: &str) -> PreparationResult {
    loop {
        let (mut result, same_installer) = {
            let mut state = update_state();
            let installer = state
                .offered
                .as_ref()
                .filter(|installer| installer.version == version)
                .ok_or(UPDATE_UNAVAILABLE)?
                .clone();
            if state
                .preparing
                .as_ref()
                .is_some_and(|work| work.result.has_changed().is_err())
            {
                state.preparing = None;
            }

            if let Some(active) = &state.preparing {
                (active.result.clone(), active.installer == installer)
            } else {
                let (sender, receiver) = watch::channel(None);
                state.preparing = Some(Preparation {
                    installer: installer.clone(),
                    result: receiver.clone(),
                });
                // The shared work survives the initiating window closing.
                tokio::task::spawn(prepare_installer(app.clone(), installer, sender));
                (receiver, true)
            }
        };

        let outcome = result.wait_for(Option::is_some).await;
        if same_installer {
            return outcome
                .map_err(|_| "update_error:prepare:更新准备任务中断".to_string())?
                .clone()
                .expect("preparation task returned an outcome");
        }
    }
}

pub fn prepared_version() -> Option<String> {
    update_state()
        .prepared
        .as_ref()
        .map(|prepared| prepared.installer.version.clone())
}

pub(super) fn prepared_installer(version: &str) -> Result<VerifiedInstaller, String> {
    let prepared = update_state()
        .prepared
        .as_ref()
        .filter(|prepared| prepared.installer.version == version)
        .ok_or(UPDATE_UNAVAILABLE)?
        .clone();

    let verified = prepared.installer.open_verified(&prepared.path);
    let mut state = update_state();
    if state.prepared.as_ref() != Some(&prepared) {
        return Err(UPDATE_UNAVAILABLE.into());
    }
    match verified {
        Ok(Some(file)) => Ok(VerifiedInstaller {
            path: prepared.path,
            file,
        }),
        result => {
            state.prepared = None;
            let detail = result
                .err()
                .unwrap_or_else(|| "缓存安装包已丢失或与发布校验值不符".into());
            Err(format!("update_error:installer_invalid:{detail}"))
        }
    }
}

async fn prepare_installer(
    app: DownloadTarget,
    installer: Installer,
    sender: watch::Sender<Option<PreparationResult>>,
) {
    let staged = stage(&app, &installer).await;
    let result = {
        let mut state = update_state();
        let result = if state.offered.as_ref() == Some(&installer) {
            state.prepared = None;
            staged.and_then(|staged| {
                let path = staged.commit()?;
                state.prepared = Some(PreparedInstaller {
                    installer: installer.clone(),
                    path,
                });
                Ok(())
            })
        } else {
            drop(staged);
            Err(UPDATE_UNAVAILABLE.to_owned())
        };
        // Release discarded temporary files before a new preparation can reuse the directory.
        state.preparing = None;
        result
    };
    if result.is_ok() {
        installer.emit_progress(&app, installer.size, true);
    }
    sender.send_replace(Some(result));
}

enum StagedInstaller {
    Cached(PathBuf),
    Downloaded {
        partial: PartialInstaller,
        destination: PathBuf,
    },
}

impl StagedInstaller {
    fn commit(self) -> Result<PathBuf, String> {
        match self {
            Self::Cached(path) => Ok(path),
            Self::Downloaded {
                partial,
                destination,
            } => {
                check_cache_directories(&destination)?;
                if regular_file_metadata(&partial.path)?.is_none() {
                    return Err("更新暂存文件已丢失".into());
                }
                fs::rename(&partial.path, &destination).map_err(|error| error.to_string())?;
                Ok(destination)
            }
        }
    }
}

async fn stage(app: &DownloadTarget, installer: &Installer) -> Result<StagedInstaller, String> {
    let app_directory = app.directory.clone();
    let directory = app_directory.join(UPDATE_DIRECTORY);
    let destination = directory.join(INSTALLER_FILENAME);
    let partial = directory.join(PARTIAL_FILENAME);
    let local_check = {
        let installer = installer.clone();
        let destination = destination.clone();
        let partial = partial.clone();
        tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&app_directory).map_err(|error| error.to_string())?;
            check_directory(&app_directory)?;
            match fs::create_dir(&directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.to_string()),
            }
            check_directory(&directory)?;
            remove_owned_file(&partial)?;

            if installer.open_verified(&destination)?.is_some() {
                return Ok(true);
            }
            remove_owned_file(&destination)?;
            Ok::<_, String>(false)
        })
        .await
        .map_err(|error| error.to_string())??
    };
    if local_check {
        return Ok(StagedInstaller::Cached(destination));
    }

    let file = match download(app, installer, &partial, true).await {
        Ok(file) => file,
        Err(DownloadError::Request(error))
            if error.status().is_none()
                || error.status() == Some(reqwest::StatusCode::FORBIDDEN) =>
        {
            download(app, installer, &partial, false)
                .await
                .map_err(DownloadError::message)?
        }
        Err(error) => return Err(error.message()),
    };
    Ok(StagedInstaller::Downloaded {
        partial: file,
        destination,
    })
}

struct PartialInstaller {
    path: PathBuf,
}

impl Drop for PartialInstaller {
    fn drop(&mut self) {
        if check_cache_directories(&self.path).is_ok() {
            let _ = remove_owned_file(&self.path);
        }
    }
}

enum DownloadError {
    Request(reqwest::Error),
    Local(String),
}

impl DownloadError {
    fn message(self) -> String {
        let detail = match self {
            Self::Request(error) => error.without_url().to_string(),
            Self::Local(message) => message,
        };
        format!("update_error:prepare:{detail}")
    }
}

async fn download(
    app: &DownloadTarget,
    installer: &Installer,
    path: &Path,
    use_system_proxy: bool,
) -> Result<PartialInstaller, DownloadError> {
    let client = build_release_http_client(
        DOWNLOAD_TIMEOUT,
        use_system_proxy,
        &[
            "github.com",
            "release-assets.githubusercontent.com",
            "objects.githubusercontent.com",
        ],
    )
    .map_err(DownloadError::Local)?;
    let mut response = client
        .get(installer.url.clone())
        .header(reqwest::header::USER_AGENT, "NoteBoard")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(DownloadError::Request)?;

    check_cache_directories(path).map_err(DownloadError::Local)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| DownloadError::Local(error.to_string()))?;
    let partial = PartialInstaller {
        path: path.to_owned(),
    };
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = Sha256::new();
    let mut bytes = 0_u64;
    let mut last_event = Instant::now();
    installer.emit_progress(app, 0, false);
    while let Some(chunk) = response.chunk().await.map_err(DownloadError::Request)? {
        bytes = bytes.saturating_add(chunk.len() as u64);
        if bytes > installer.size {
            return Err(DownloadError::Local(
                "安装包超过发布信息中的文件大小".into(),
            ));
        }
        file.write_all(&chunk)
            .await
            .map_err(|error| DownloadError::Local(error.to_string()))?;
        hash.update(&chunk);
        if last_event.elapsed() >= PROGRESS_INTERVAL {
            installer.emit_progress(app, bytes, false);
            last_event = Instant::now();
        }
    }

    if bytes != installer.size || format!("{:x}", hash.finalize()) != installer.sha256 {
        return Err(DownloadError::Local(
            "安装包大小或 SHA-256 与发布信息不符".into(),
        ));
    }
    file.sync_all()
        .await
        .map_err(|error| DownloadError::Local(error.to_string()))?;
    Ok(partial)
}

fn check_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        return Err("更新缓存目录无效".into());
    }
    Ok(())
}

fn check_cache_directories(file: &Path) -> Result<(), String> {
    let directory = file.parent().ok_or("更新缓存目录无效")?;
    let app_directory = directory.parent().ok_or("更新缓存目录无效")?;
    check_directory(app_directory)?;
    check_directory(directory)
}

fn is_reparse_point(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_symlink()
    }
}

fn regular_file_metadata(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !is_reparse_point(&metadata) => Ok(Some(metadata)),
        Ok(_) => Err("更新缓存路径需要是普通文件".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn remove_owned_file(path: &Path) -> Result<(), String> {
    if regular_file_metadata(path)?.is_some() {
        fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "NoteBoard_2.3.4_x64-setup.exe";
    const URL: &str = "https://github.com/ShallowDream724/NoteBoard/releases/download/v2.3.4/NoteBoard_2.3.4_x64-setup.exe";
    const DIGEST: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn official_installer_requires_exact_asset_and_sha256() {
        let release = |name: &str, url: &str, size, digest: &str| {
            Installer::from_release("2.3.4", "v2.3.4", name, url, size, digest)
        };
        assert!(release(NAME, URL, 3, DIGEST).is_some());
        assert!(release("NoteBoard_2.3.4_x64.msi", URL, 3, DIGEST).is_none());
        assert!(release(NAME, &URL.replace("v2.3.4/", "v2.3.3/"), 3, DIGEST).is_none());
        assert!(release(NAME, &URL.replace("ShallowDream724", "Other"), 3, DIGEST).is_none());
        assert!(release(NAME, &format!("{URL}?redirect=1"), 3, DIGEST).is_none());
        assert!(release(NAME, URL, 0, DIGEST).is_none());
        assert!(release(NAME, URL, 3, "sha256:abc").is_none());
        assert!(release(NAME, URL, 3, "").is_none());
    }

    #[test]
    fn cache_rejects_truncated_and_same_size_tampered_installers() {
        let installer = Installer::from_release("2.3.4", "v2.3.4", NAME, URL, 3, DIGEST).unwrap();
        let app_directory = tempfile::tempdir().unwrap();
        let cache_directory = app_directory.path().join(UPDATE_DIRECTORY);
        fs::create_dir(&cache_directory).unwrap();
        let path = cache_directory.join(INSTALLER_FILENAME);

        assert!(installer.open_verified(&path).unwrap().is_none());
        for (contents, valid) in [
            (&b"ab"[..], false),
            (&b"ABC"[..], false),
            (&b"abc"[..], true),
        ] {
            fs::write(&path, contents).unwrap();
            assert_eq!(installer.open_verified(&path).unwrap().is_some(), valid);
        }
    }

    #[cfg(windows)]
    #[test]
    fn verified_installer_lease_blocks_writes_and_deletion() {
        let installer = Installer::from_release("2.3.4", "v2.3.4", NAME, URL, 3, DIGEST).unwrap();
        let app_directory = tempfile::tempdir().unwrap();
        let cache_directory = app_directory.path().join(UPDATE_DIRECTORY);
        fs::create_dir(&cache_directory).unwrap();
        let path = cache_directory.join(INSTALLER_FILENAME);
        fs::write(&path, b"abc").unwrap();

        let lease = installer.open_verified(&path).unwrap().unwrap();
        assert!(File::open(&path).is_ok());
        assert!(fs::write(&path, b"ABC").is_err());
        assert!(fs::remove_file(&path).is_err());
        drop(lease);
        fs::remove_file(&path).unwrap();
    }
}
