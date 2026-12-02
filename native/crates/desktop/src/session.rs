use crate::palette::ThemeName;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum View {
    #[default]
    Source,
    Note,
    Html,
    Delimited,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct Session {
    pub root: Option<PathBuf>,
    pub expanded: Vec<PathBuf>,
    pub tabs: Vec<SavedTab>,
    pub active: Option<PathBuf>,
    pub theme: ThemeName,
    pub sidebar_hidden: bool,
    pub sidebar_width: Option<f32>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub(crate) struct SavedTab {
    pub path: PathBuf,
    pub view: View,
    pub caret: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<noteboard_workspace::Encoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_draft: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_utf16: Option<usize>,
}

impl Session {
    fn path() -> io::Result<PathBuf> {
        Ok(noteboard_workspace::state_directory()?.join("session.json"))
    }

    pub fn load() -> io::Result<Self> {
        match fs::read(Self::path()?) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => crate::session_legacy::load(),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        noteboard_workspace::write_state(&Self::path()?, &bytes)
    }
}
