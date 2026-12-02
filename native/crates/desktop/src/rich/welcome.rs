use crate::{app::Desktop, format::FileKind, source::SourceEditor};
use cpui::Ui;
use noteboard_document::{Document, Format};
use std::{fs, io, path::Path};

const SHOWCASE: &str = include_str!("../../../../../src/features/welcome/showcase.nb");
const SEEN: &str = "introduction-seen";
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
        let language = tab.format.language;
        let Some(loaded) = tab.ready_mut() else {
            return;
        };
        let mut source = SourceEditor::new(document.source());
        source.set_language(language);
        source.set_soft_wrap(loaded.source.soft_wrap());
        loaded.source = source;
        if let Some(note) = &mut loaded.note {
            note.document = document;
        }
        if let Err(error) = loaded.sync_note() {
            self.report(format!("无法打开功能示例：{error}"), true);
            return;
        }
        if let Ok(directory) = noteboard_workspace::state_directory() {
            let _ = noteboard_workspace::write_state(&directory.join(SEEN), b"1\n");
        }
    }
}

pub(crate) fn first_run_showcase() -> bool {
    noteboard_workspace::state_directory().is_ok_and(|directory| unseen_profile(&directory))
}

fn unseen_profile(directory: &Path) -> bool {
    !directory.join(SEEN).exists() && !directory.join("session.json").exists()
}

fn sample() -> io::Result<Document> {
    sample_in(&noteboard_workspace::state_directory()?)
}

fn sample_in(directory: &Path) -> io::Result<Document> {
    let assets = directory.join("showcase-assets");
    fs::create_dir_all(&assets)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_profile_uses_the_existing_sample_without_touching_a_saved_session() {
        let directory = tempfile::tempdir().unwrap();
        assert!(unseen_profile(directory.path()));
        let doc = sample_in(directory.path()).unwrap();
        assert!(doc.block_slice().len() > 8);
        assert!(doc.source().contains("showcase-assets/morning.png"));
        assert!(ASSETS.iter().all(|(name, bytes)| {
            directory
                .path()
                .join("showcase-assets")
                .join(name)
                .metadata()
                .is_ok_and(|file| file.len() == bytes.len() as u64)
        }));
        fs::write(directory.path().join(SEEN), b"1\n").unwrap();
        assert!(!unseen_profile(directory.path()));
        let newer = tempfile::tempdir().unwrap();
        fs::write(newer.path().join("session.json"), b"{}").unwrap();
        assert!(!unseen_profile(newer.path()));
    }
}
