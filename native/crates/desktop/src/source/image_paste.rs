use cpui::Waker;
use noteboard_clipboard::BitmapPaste;
use std::{
    io,
    ops::Range,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

#[derive(Default)]
pub(super) struct Images {
    pub allowed: bool,
    pub error: Option<String>,
    request: Option<Request>,
}

struct Request {
    revision: u64,
    selection: Range<usize>,
    result: Receiver<io::Result<String>>,
}

impl Images {
    pub fn start(&mut self, revision: u64, selection: Range<usize>, wake: Waker) -> io::Result<()> {
        if self.request.is_some() {
            return Ok(());
        }
        let Some(image) = BitmapPaste::capture()? else {
            return Ok(());
        };
        let (send, result) = channel();
        std::thread::Builder::new()
            .name("noteboard-source-image-paste".into())
            .spawn(move || {
                if send.send(image.stage()).is_ok() {
                    wake.wake();
                }
            })?;
        self.request = Some(Request {
            revision,
            selection,
            result,
        });
        Ok(())
    }

    pub fn finish(&mut self, revision: u64) -> Option<(Range<usize>, String)> {
        let result = match self.request.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("剪贴板处理已中断")),
        };
        let request = self.request.take().unwrap();
        if revision != request.revision {
            self.error = Some("文档已变化，请在目标位置重新粘贴图片。".into());
            return None;
        }
        match result {
            Ok(image) => Some((request.selection, format!("![图片](<{image}>)"))),
            Err(error) => {
                self.error = Some(format!("无法粘贴图片：{error}"));
                None
            }
        }
    }
}
