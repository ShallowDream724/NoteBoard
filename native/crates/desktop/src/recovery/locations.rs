use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Mutex,
};

const BODY_DIRECTORY: &str = ".noteboard-recovery";
const HISTORY_FILE: &str = "staging-locations.json";
static HISTORY_WRITE: Mutex<()> = Mutex::new(());

pub(crate) fn configured_path(config: &str) -> PathBuf {
    if config.trim().is_empty() {
        noteboard_settings::default_staging_directory().into()
    } else {
        config.trim().into()
    }
}

pub(crate) fn bodies(config: &str) -> io::Result<PathBuf> {
    Ok(absolute(config)?.join(BODY_DIRECTORY))
}

pub(super) fn valid_body_directory(path: &Path) -> bool {
    path.is_absolute() && path.file_name().is_some_and(|name| name == BODY_DIRECTORY)
}

pub(crate) fn ensure(config: &str) -> io::Result<PathBuf> {
    let path = absolute(config)?;
    fs::create_dir_all(&path)?;
    Ok(path)
}

pub(crate) fn remember(old: &str, new: &str) -> io::Result<()> {
    let path = noteboard_workspace::state_directory()?.join(HISTORY_FILE);
    let _write = HISTORY_WRITE.lock().expect("staging history write lock");
    save_history(&path, old, new)
}

pub(crate) fn previous_paths(current: &Path) -> io::Result<Vec<PathBuf>> {
    let path = noteboard_workspace::state_directory()?.join(HISTORY_FILE);
    let mut roots = load_history(&path)?;
    roots.retain(|path| path != current);
    Ok(roots)
}

fn absolute(config: &str) -> io::Result<PathBuf> {
    let path = configured_path(config);
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "请选择本机文件夹的绝对路径",
        ));
    }
    Ok(path)
}

fn load_history(path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut data = Vec::new();
    file.by_ref().take(4 * 1024 * 1024).read_to_end(&mut data)?;
    let mut locations: Vec<PathBuf> = serde_json::from_slice(&data).map_err(io::Error::other)?;
    locations.retain(|location| location.is_absolute());
    Ok(locations)
}

fn save_history(path: &Path, old: &str, new: &str) -> io::Result<()> {
    let new = ensure(new)?;
    fs::create_dir_all(new.join(BODY_DIRECTORY))?;
    let mut history = load_history(path)?;
    for location in absolute(old).into_iter().chain(std::iter::once(new)) {
        history.retain(|existing| existing != &location);
        history.insert(0, location);
    }
    noteboard_workspace::write_state(
        path,
        &serde_json::to_vec(&history).map_err(io::Error::other)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_location_preserves_ordinary_files_at_every_root() {
        let temp = tempfile::tempdir().unwrap();
        let history = temp.path().join("locations.json");
        let old = temp.path().join("旧版暂存区");
        let new = temp.path().join("新暂存区");
        fs::create_dir(&old).unwrap();
        let draft = old.join("旧版暂存.md");
        fs::write(&draft, "原草稿").unwrap();
        save_history(&history, old.to_str().unwrap(), new.to_str().unwrap()).unwrap();
        save_history(&history, new.to_str().unwrap(), old.to_str().unwrap()).unwrap();
        assert_eq!(load_history(&history).unwrap(), [old, new]);
        assert_eq!(fs::read_to_string(draft).unwrap(), "原草稿");
    }
}
