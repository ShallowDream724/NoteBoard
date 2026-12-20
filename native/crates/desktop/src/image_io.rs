//! Bounded reads shared by previews and image placement. Callers supply their own byte budget.

use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use reqwest::{Url, blocking::Client, redirect::Policy};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{LazyLock, mpsc},
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct FileStamp {
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}

impl FileStamp {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let metadata = path.metadata().ok()?;
        Some(Self {
            size: metadata.len(),
            modified: metadata.modified().ok()?,
            created: metadata.created().ok(),
        })
    }

    pub(crate) fn background(
        path: PathBuf,
        wake: cpui::Waker,
    ) -> Option<mpsc::Receiver<Option<Self>>> {
        type Request = (PathBuf, cpui::Waker, mpsc::Sender<Option<FileStamp>>);
        static QUEUE: LazyLock<mpsc::SyncSender<Request>> = LazyLock::new(|| {
            let (send, receive) = mpsc::sync_channel::<Request>(8);
            std::thread::spawn(move || {
                while let Ok((path, wake, send)) = receive.recv() {
                    if send.send(FileStamp::read(&path)).is_ok() {
                        wake.wake();
                    }
                }
            });
            send
        });
        let (send, receive) = mpsc::channel();
        QUEUE.try_send((path, wake, send)).ok()?;
        Some(receive)
    }
}

pub(crate) fn client(slot: &mut Option<Client>, redirect: Policy) -> Result<&Client, String> {
    if slot.is_none() {
        *slot = Some(
            Client::builder()
                .redirect(redirect)
                .connect_timeout(Duration::from_secs(6))
                .timeout(Duration::from_secs(20))
                .referer(false)
                .build()
                .map_err(|error| error.to_string())?,
        );
    }
    Ok(slot.as_ref().unwrap())
}

pub(crate) fn download(client: &Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let url = Url::parse(url).map_err(|_| "图片地址无效")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("只能下载 HTTP 或 HTTPS 图片。".into());
    }
    let response = client
        .get(url)
        .send()
        .and_then(|res| res.error_for_status())
        .map_err(|error| {
            if error.is_timeout() {
                "图片下载超时，请稍后重试。".to_owned()
            } else {
                format!("图片下载失败：{}", error.without_url())
            }
        })?;
    if response
        .content_length()
        .is_some_and(|bytes| bytes > limit as u64)
    {
        return Err("图片超过大小限制。".into());
    }
    limited_read(response, limit)
}

pub(crate) fn limited_read(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("图片超过大小限制。".into());
    }
    Ok(bytes)
}

pub(crate) fn decode_data_url(src: &str, limit: usize) -> Result<Vec<u8>, String> {
    let (kind, bytes) = src.split_once(',').ok_or("无效的图片数据地址")?;
    if !kind
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:image/"))
    {
        return Err("数据地址不包含图片".into());
    }
    let base64 = kind
        .rsplit(';')
        .next()
        .is_some_and(|flag| flag.eq_ignore_ascii_case("base64"));
    let maximum = if base64 { limit.div_ceil(3) * 4 } else { limit };
    let unescaped: Vec<_> = percent_decode_str(bytes)
        .filter(|byte| !base64 || !byte.is_ascii_whitespace())
        .take(maximum + 1)
        .collect();
    if unescaped.len() > maximum {
        return Err("图片数据过大".into());
    }
    let decoded = if base64 {
        STANDARD
            .decode(unescaped)
            .map_err(|_| "图片 Base64 数据无效")?
    } else {
        unescaped
    };
    if decoded.len() > limit {
        return Err("图片数据过大".into());
    }
    Ok(decoded)
}
