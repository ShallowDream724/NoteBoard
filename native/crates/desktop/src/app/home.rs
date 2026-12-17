use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use cpui::{IconName, Ui};
use noteboard_workspace::{file_key, state_directory, write_state};

use crate::{
    format::{FileFormat, FileKind},
    session::Session,
    source::SourceEditor,
    tab::Tab,
    tree::Tree,
};

use super::Desktop;

const WORKSPACE_LIMIT: usize = 24;

#[derive(Clone, Copy)]
pub(crate) struct RecentItem<'a> {
    pub path: &'a Path,
    pub open: bool,
}

pub(crate) struct RecentHistory<'a> {
    pub workspaces: Vec<RecentItem<'a>>,
    pub files: Vec<RecentItem<'a>>,
}

#[derive(Clone, Copy)]
pub(crate) struct NewDocument {
    pub name: &'static str,
    pub extension: &'static str,
    pub description: &'static str,
    pub icon: IconName,
    pub initial: &'static str,
    specialty: bool,
}

impl NewDocument {
    const fn new(
        name: &'static str,
        extension: &'static str,
        description: &'static str,
        icon: IconName,
        initial: &'static str,
    ) -> Self {
        Self {
            name,
            extension,
            description,
            icon,
            initial,
            specialty: false,
        }
    }

    const fn specialty(
        name: &'static str,
        extension: &'static str,
        description: &'static str,
        icon: IconName,
    ) -> Self {
        Self {
            name,
            extension,
            description,
            icon,
            initial: "",
            specialty: true,
        }
    }

    pub fn visible(self, pure_markdown: bool) -> bool {
        (!self.specialty || cfg!(windows)) && (!pure_markdown || self.extension != "nb")
    }

    pub fn label(self) -> String {
        format!("{} (.{})", self.name, self.extension)
    }

    fn draft_name(self) -> String {
        format!("未命名.{}", self.extension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn specialty_drafts_are_editable_without_a_file_or_saved_session_entry() {
        let entries = PRIMARY.iter().chain(MORE).filter(|entry| entry.specialty);
        assert_eq!(entries.clone().count(), 4);
        for entry in entries {
            let tab = Tab::specialty_tab(1, entry.draft_name());
            assert!(tab.path.is_none() && tab.saved_tab().is_none());
            assert_eq!(FileFormat::for_path(Path::new(&tab.title)).kind, FileKind::Specialty);
        }
    }
}

pub(crate) const PRIMARY: &[NewDocument] = &[
    NewDocument::new(
        "新建 NoteBoard 文档",
        "nb",
        "完整保留文字与表格排版",
        IconName::FileText,
        "",
    ),
    NewDocument::new(
        "新建 Markdown 笔记",
        "md",
        "富文本与源码双模笔记",
        IconName::FileText,
        "",
    ),
    NewDocument::new(
        "新建文本文档",
        "txt",
        "轻量纯文本记录与备忘",
        IconName::FileText,
        "",
    ),
    NewDocument::specialty(
        "新建多维表格",
        "bitable",
        "结构化数据与看板视图",
        IconName::Table,
    ),
    NewDocument::specialty(
        "新建自由画板",
        "excalidraw",
        "Excalidraw 自由手绘与白板",
        IconName::PenTool,
    ),
    NewDocument::specialty(
        "新建思维导图",
        "mindmap",
        "大纲 ⇄ 脑图双模切换",
        IconName::GitBranch,
    ),
];

pub(crate) const MORE: &[NewDocument] = &[
    NewDocument::specialty(
        "Draw.io 架构图",
        "drawio",
        "专业系统架构与业务流程图",
        IconName::Diagram,
    ),
    NewDocument::new(
        "信息图",
        "infographic",
        "指标看板、时间线与漏斗等可视化",
        IconName::FileCode,
        "type: metric-cards\n",
    ),
    NewDocument::new(
        "Mermaid 图表",
        "mmd",
        "时序图、流程图与状态机脚本",
        IconName::FileCode,
        "graph TD\n    A[开始] --> B(处理中)\n    B --> C[结束]\n",
    ),
    NewDocument::new(
        "PlantUML 建模",
        "puml",
        "类图、时序图与系统组件图",
        IconName::FileCode,
        "@startuml\nactor 用户 as User\nparticipant 系统 as System\nUser -> System: 登录请求\n@enduml\n",
    ),
    NewDocument::new(
        "JSON 配置文件",
        "json",
        "JSON 数据、格式化与校验",
        IconName::Braces,
        "{\n  \"name\": \"NoteBoard\"\n}\n",
    ),
    NewDocument::new(
        "SQL 数据库脚本",
        "sql",
        "SQL 数据库查询与 DDL 语句",
        IconName::FileCode,
        "SELECT * FROM notes WHERE is_active = 1;\n",
    ),
    NewDocument::new(
        "YAML 配置文件",
        "yaml",
        "YAML 服务配置与清单管理",
        IconName::FileCode,
        "name: NoteBoard\nenabled: true\n",
    ),
    NewDocument::new(
        "XML 标记文档",
        "xml",
        "XML 结构化标记与配置",
        IconName::Code,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root>\n  <item name=\"NoteBoard\" />\n</root>\n",
    ),
];

pub(crate) struct Home {
    pub workspaces: Vec<Session>,
    pub picker: Option<super::path_picker::Picker>,
    dismissed: HashSet<PathBuf>,
    persist: bool,
}

impl Home {
    pub fn new(persist: bool) -> Self {
        Self {
            picker: None,
            workspaces: if persist {
                read_workspaces()
            } else {
                Vec::new()
            },
            dismissed: HashSet::new(),
            persist,
        }
    }

    pub fn opened_workspace(&mut self, path: &Path) {
        self.dismissed.remove(path);
    }

    pub fn refresh(&mut self) {
        if self.persist {
            self.workspaces = read_workspaces();
        }
    }

    fn replace_workspace(&mut self, root: &Path, session: Option<Session>) -> io::Result<()> {
        self.refresh();
        self.workspaces
            .retain(|prior| prior.root.as_deref() != Some(root));
        if let Some(session) = session {
            self.workspaces.insert(0, session);
            self.workspaces.truncate(WORKSPACE_LIMIT);
        }
        if self.persist {
            write_state(&workspaces_path()?, &serde_json::to_vec(&self.workspaces)?)?;
        }
        Ok(())
    }
}

fn workspaces_path() -> io::Result<PathBuf> {
    Ok(state_directory()?.join("recent-workspaces.json"))
}

fn read_workspaces() -> Vec<Session> {
    let Ok(path) = workspaces_path() else {
        return Vec::new();
    };
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() <= 8 * 1024 * 1024)
        && let Ok(data) = fs::read(path)
        && let Ok(mut sessions) = serde_json::from_slice::<Vec<Session>>(&data)
    {
        sessions.retain(|session| session.root.as_ref().is_some_and(|root| root.is_absolute()));
        sessions.truncate(WORKSPACE_LIMIT);
        return sessions;
    }
    Vec::new()
}

impl Desktop {
    pub fn create_document(&mut self, entry: NewDocument, ui: &mut Ui<'_>) {
        if self.files.busy
            || !entry.visible(self.preferences.values().editor.pure_markdown)
        {
            return;
        }
        let title = entry.draft_name();
        #[cfg(windows)]
        if entry.specialty {
            let id = self.next_tab_id();
            self.tabs.push(Tab::specialty_tab(id, title));
            self.activate(id, ui);
            return;
        }
        let format = FileFormat::for_path(Path::new(&title));
        if format.kind.note().is_some() || entry.extension == "txt" {
            self.new_tab(format.kind, ui);
            return;
        }
        if format.kind != FileKind::Source {
            self.report(format!("无法新建 .{} 源文档。", entry.extension), true);
            return;
        }
        let id = self.next_tab_id();
        let mut tab = Tab::draft(id, format);
        tab.title = title;
        if let Some(loaded) = tab.ready_mut() {
            loaded.source = SourceEditor::new(entry.initial);
            loaded.source.set_language(format.source_language());
            loaded.source.set_soft_wrap(self.soft_wrap);
        }
        self.tabs.push(tab);
        self.activate(id, ui);
    }

    pub fn open_staging_area(&mut self, ui: &Ui<'_>) {
        let configured = &self.preferences.values().file.staging_directory;
        match crate::recovery::locations::ensure(configured) {
            Ok(path) => self.open_folder(path, ui),
            Err(error) => self.report(format!("无法打开暂存区：{error}"), true),
        }
    }

    /// Project the saved lists without opening files or changing their order on disk.
    pub(crate) fn recent_history(&self) -> RecentHistory<'_> {
        use super::external::path_key;
        let open: HashSet<_> = self.tabs.iter()
            .filter(|tab| !tab.parked)
            .filter_map(|tab| tab.path.as_deref().map(path_key))
            .collect();
        let root = self.tree.root.as_deref().map(path_key);
        let mut workspaces = Vec::new();
        if self.preferences.values().file.restore_session {
            let mut seen = HashSet::new();
            for session in &self.home.workspaces {
                let Some(path) = session.root.as_deref() else { continue };
                let key = path_key(path);
                // A different folder also restores the tree, even if its files are open.
                let current = root.as_ref() == Some(&key);
                if seen.insert(key) {
                    workspaces.push(RecentItem {
                        path,
                        open: current && session.tabs.iter().all(|tab| open.contains(&path_key(&tab.path))),
                    });
                }
            }
        }
        let files = self.navigation.recent.iter().map(|path| RecentItem {
            path,
            open: open.contains(&path_key(path)),
        }).collect();
        RecentHistory { workspaces, files }
    }

    pub(super) fn remember_workspace(&mut self) {
        if !self.preferences.values().file.restore_session {
            return;
        }
        let Some(root) = self.tree.root.clone() else {
            return;
        };
        if self.home.dismissed.contains(&root) {
            return;
        }
        let previous = self
            .home
            .workspaces
            .iter()
            .find(|item| item.root.as_ref() == Some(&root));
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| {
                !tab.parked
                    && tab
                        .path
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&root))
            })
            .filter_map(Tab::saved_tab)
            .filter(|tab| tab.restored_draft.is_none() && tab.path.starts_with(&root))
            .collect();
        let active = self
            .session_active_tab()
            .and_then(Tab::session_path)
            .or_else(|| previous.and_then(|session| session.active.clone()))
            .filter(|path| tabs.iter().any(|tab| &tab.path == path))
            .or_else(|| tabs.first().map(|tab| tab.path.clone()));
        let session = (!tabs.is_empty()).then(|| Session {
            root: Some(root.clone()),
            expanded: self.tree.paths(),
            tabs,
            active,
            theme: self.theme,
            sidebar_hidden: false,
            sidebar_width: Some(self.sidebar_width),
        });
        if let Err(error) = self.home.replace_workspace(&root, session) {
            eprintln!("无法保存最近工作区记录：{error}");
        }
    }

    pub fn remove_workspace(&mut self, root: &Path) {
        if let Err(error) = self.home.replace_workspace(root, None) {
            self.report(format!("无法移除工作区记录：{error}"), true);
        } else {
            self.home.dismissed.insert(root.to_owned());
        }
    }

    pub fn resume_workspace(&mut self, root: &Path, ui: &mut Ui<'_>) {
        if self.files.busy || self.pending_close.is_some() {
            return;
        }
        let Some(session) = self
            .home
            .workspaces
            .iter()
            .find(|prior| prior.root.as_deref() == Some(root))
            .cloned()
        else {
            return;
        };
        let root = match file_key(root) {
            Ok(root) if root.is_dir() => root,
            _ => {
                self.report("无法恢复：工作区文件夹已不存在。", true);
                return;
            }
        };
        if self.tree.root.as_ref() != Some(&root) {
            self.remember_workspace();
        }
        let generation = self.tree.generation.wrapping_add(1);
        let show_hidden = self.tree.show_hidden;
        self.tree = Tree::new(Some(root.clone()), session.expanded);
        self.tree.generation = generation;
        self.tree.show_hidden = show_hidden;
        self.sidebar_hidden = false;
        if let Some(width) = session.sidebar_width {
            self.sidebar_width = width.clamp(super::MIN_SIDEBAR_WIDTH, super::MAX_SIDEBAR_WIDTH);
        }
        self.files.replace_selection(None);
        self.refresh_tree(ui);
        let mut first = None;
        let mut active = None;
        for descriptor in session.tabs {
            let Ok(path) = file_key(&descriptor.path) else {
                continue;
            };
            if !path.starts_with(&root) || !path.is_file() {
                continue;
            }
            let before = self.tabs.len();
            let Some(id) = self.register_file(&path) else {
                continue;
            };
            if self.tabs.len() != before
                && let Some(tab) = self.tab_mut(id)
            {
                tab.restore_reading_state(&descriptor);
            }
            first.get_or_insert(id);
            if session.active.as_ref() == Some(&descriptor.path) {
                active = Some(id);
            }
        }
        if let Some(id) = active.or(first) {
            self.activate(id, ui);
        }
    }
}

pub(crate) fn local_path(value: &str) -> Option<PathBuf> {
    let value = value.trim().trim_start_matches('\u{feff}');
    let value = value
        .strip_prefix('"')
        .and_then(|path| path.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('\'')
                .and_then(|path| path.strip_suffix('\''))
        })
        .unwrap_or(value)
        .trim();
    let uri = value
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"));
    let path = if uri {
        reqwest::Url::parse(value).ok()?.to_file_path().ok()?
    } else {
        PathBuf::from(value)
    };
    let has_control = |s: &str| s.bytes().any(|b| b < b' ');
    (path.is_absolute() && !has_control(value) && !has_control(&path.to_string_lossy()))
        .then_some(path)
}
