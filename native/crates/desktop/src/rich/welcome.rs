use crate::{app::Desktop, format::FileKind};
use cpui::Ui;
use noteboard_document::{Document, Format};
use std::{fs, io};

const SHOWCASE: &str = include_str!("../../../../../src/features/welcome/showcase.nb");
const ASSETS: [(&str, &[u8]); 3] = [
    (
        "morning.png",
        include_bytes!("../../../../../examples/assets/morning.png"),
    ),
    (
        "forest.png",
        include_bytes!("../../../../../examples/assets/forest.png"),
    ),
    (
        "evening.png",
        include_bytes!("../../../../../examples/assets/evening.png"),
    ),
];

impl Desktop {
    pub(crate) fn open_showcase(&mut self, ui: &Ui<'_>) {
        let document = match sample() {
            Ok(document) => document,
            Err(error) => {
                self.report(format!("无法打开功能示例：{error}"), true);
                return;
            }
        };
        self.new_tab(FileKind::NoteBoard, ui);
        let Some(id) = self.active else { return };
        let Some(tab) = self.tab_mut(id) else { return };
        tab.title = "欢迎使用 NoteBoard.nb".into();
        let Some(loaded) = tab.ready_mut() else {
            return;
        };
        loaded.source.replace(0..0, document.source());
        loaded.source.select_range(0..0);
        loaded.source.mark_saved();
        if let Some(note) = &mut loaded.note {
            note.document = document;
        }
        if let Err(error) = loaded.sync_note() {
            self.report(format!("无法打开功能示例：{error}"), true);
        }
    }
}

fn sample() -> io::Result<Document> {
    let assets = noteboard_workspace::state_directory()?.join("showcase-assets");
    let mut document = SHOWCASE.to_owned();
    for (name, bytes) in ASSETS {
        let path = assets.join(name);
        if fs::read(&path).ok().as_deref() != Some(bytes) {
            noteboard_workspace::write_state(&path, bytes)?;
        }
        let encoded = serde_json::to_string(&path.to_string_lossy().replace('\\', "/"))
            .map_err(io::Error::other)?;
        document = document.replace(&format!("\"./assets/{name}\""), &encoded);
    }
    Ok(Document::open(Format::NoteBoard, &document))
}
