use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

static WRITES: Mutex<()> = Mutex::new(());
static IDS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Data {
    #[serde(default = "version")]
    schema_version: u32,
    #[serde(default)]
    pub roots: Vec<Entry>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

fn version() -> u32 {
    1
}

impl Default for Data {
    fn default() -> Self {
        Self {
            schema_version: version(),
            roots: Vec::new(),
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(super) enum Entry {
    Folder {
        id: String,
        name: String,
        #[serde(default)]
        children: Vec<Entry>,
        #[serde(flatten)]
        extra: Map<String, Value>,
    },
    File {
        id: String,
        name: String,
        path: PathBuf,
        #[serde(flatten)]
        extra: Map<String, Value>,
    },
}

impl Entry {
    pub fn id(&self) -> &str {
        match self {
            Self::Folder { id, .. } | Self::File { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Folder { name, .. } | Self::File { name, .. } => name,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        match self {
            Self::Folder { children, .. } => children,
            Self::File { .. } => &[],
        }
    }
}

pub(super) fn find<'a>(entries: &'a [Entry], id: &str) -> Option<&'a Entry> {
    entries.iter().find_map(|entry| {
        if entry.id() == id {
            Some(entry)
        } else {
            find(entry.entries(), id)
        }
    })
}

fn find_mut<'a>(entries: &'a mut [Entry], id: &str) -> Option<&'a mut Entry> {
    for entry in entries {
        if entry.id() == id {
            return Some(entry);
        }
        if let Entry::Folder { children, .. } = entry
            && let Some(found) = find_mut(children, id)
        {
            return Some(found);
        }
    }
    None
}

fn remove(entries: &mut Vec<Entry>, target: impl Fn(&Entry) -> bool + Copy) -> Option<Entry> {
    if let Some(index) = entries.iter().position(target) {
        return Some(entries.remove(index));
    }
    for entry in entries {
        if let Entry::Folder { children, .. } = entry
            && let Some(found) = remove(children, target)
        {
            return Some(found);
        }
    }
    None
}

pub(super) enum Change {
    Add {
        folder: Option<String>,
        paths: Vec<PathBuf>,
    },
    CreateFolder {
        folder: Option<String>,
        name: String,
    },
    Rename {
        item: String,
        name: String,
    },
    Move {
        item: String,
        folder: Option<String>,
    },
    Delete(String),
}

impl Data {
    fn children(&mut self, folder: Option<&str>) -> Result<&mut Vec<Entry>, String> {
        let Some(id) = folder else {
            return Ok(&mut self.roots);
        };
        match find_mut(&mut self.roots, id) {
            Some(Entry::Folder { children, .. }) => Ok(children),
            _ => Err("找不到目标文件夹。".into()),
        }
    }

    fn edit(&mut self, change: Change) -> Result<(), String> {
        match change {
            Change::Add { folder, paths } => {
                self.children(folder.as_deref())?;
                for path in paths {
                    let new = remove(&mut self.roots, |entry| {
                        matches!(entry, Entry::File { path: existing, .. } if same_path(existing, &path))
                    }).unwrap_or_else(|| {
                        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
                        let (id, extra) = identity("fav");
                        Entry::File { id, name, path, extra }
                    });
                    self.children(folder.as_deref())?.push(new);
                }
            }
            Change::CreateFolder { folder, name } => {
                let (id, extra) = identity("folder");
                self.children(folder.as_deref())?.push(Entry::Folder {
                    id,
                    name: clean_name(&name)?,
                    children: Vec::new(),
                    extra,
                });
            }
            Change::Rename { item, name } => {
                let Some(entry) = find_mut(&mut self.roots, &item) else {
                    return Err("收藏项已移除。".into());
                };
                match entry {
                    Entry::Folder { name: current, .. } | Entry::File { name: current, .. } => {
                        *current = clean_name(&name)?
                    }
                }
            }
            Change::Move { item, folder } => {
                let entry = remove(&mut self.roots, |entry| entry.id() == item)
                    .ok_or_else(|| "收藏项已移除。".to_owned())?;
                self.children(folder.as_deref())?.push(entry);
            }
            Change::Delete(id) => {
                remove(&mut self.roots, |entry| entry.id() == id);
            }
        }
        Ok(())
    }
}

fn clean_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        Err("请输入名称。".into())
    } else {
        Ok(trimmed.to_owned())
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let normalize = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
        normalize(a) == normalize(b)
    } else {
        a == b
    }
}

fn identity(prefix: &str) -> (String, Map<String, Value>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let id = format!(
        "{prefix}_{now}_{}_{}",
        std::process::id(),
        IDS.fetch_add(1, Ordering::Relaxed)
    );
    let mut extra = Map::new();
    extra.insert("created_at".into(), now.into());
    (id, extra)
}

pub(super) fn load(path: &Path) -> Result<Data, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Data::default()),
        Err(error) => return Err(format!("无法读取收藏夹：{error}")),
    };
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let data: Data =
        serde_json::from_slice(bytes).map_err(|error| format!("收藏夹数据有误：{error}"))?;
    if data.schema_version != version() {
        return Err(format!(
            "收藏夹版本 {} 需要更新版本的 NoteBoard。",
            data.schema_version
        ));
    }
    Ok(data)
}

pub(super) fn update(path: &Path, change: Change) -> Result<Data, String> {
    let _guard = WRITES
        .lock()
        .map_err(|_| "收藏夹暂时无法保存。".to_owned())?;
    let mut data = load(path)?;
    data.edit(change)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(&data).map_err(|error| error.to_string())?;
    noteboard_workspace::write_state(path, &bytes)
        .map_err(|error| format!("无法保存收藏夹：{error}"))?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_existing_collection_with_legacy_metadata_and_merges_callers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        fs::write(&path, br#"{"schemaVersion":1,"extension":12,"roots":[{"type":"folder","id":"f","name":"Old","custom":true,"children":[{"type":"file","id":"item","name":"Original","path":"C:\\notes\\one.md","createdAt":7}]}]}"#).unwrap();
        update(
            &path,
            Change::Rename {
                item: "item".into(),
                name: "中文文档".into(),
            },
        )
        .unwrap();
        update(
            &path,
            Change::CreateFolder {
                folder: Some("f".into()),
                name: "子目录".into(),
            },
        )
        .unwrap();
        update(
            &path,
            Change::Move {
                item: "item".into(),
                folder: None,
            },
        )
        .unwrap();
        let value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["extension"], 12);
        assert_eq!(value["roots"][0]["custom"], true);
        assert_eq!(value["roots"][0]["children"][0]["name"], "子目录");
        assert_eq!(value["roots"][1]["createdAt"], 7);
        assert_eq!(value["roots"][1]["name"], "中文文档");
        assert_eq!(value["roots"][1]["path"], r"C:\notes\one.md");
    }

    #[test]
    fn invalid_legacy_data_and_ancestor_moves_leave_disk_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("favorites.json");
        for bytes in [b"damaged".as_slice(), br#"{"schemaVersion":1,"roots":[{"type":"folder","id":"f","name":"f","children":[{"type":"folder","id":"child","name":"child"}]}]}"#] {
            fs::write(&path, bytes).unwrap();
            assert!(update(&path, Change::Move { item: "f".into(), folder: Some("child".into()) }).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }
}
