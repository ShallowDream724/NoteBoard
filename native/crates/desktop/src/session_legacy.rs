//! Read-only first launch migration from the WebView application's profile.
use crate::{
    palette::ThemeName,
    session::{SavedTab, Session, View},
};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

pub(crate) fn load() -> io::Result<Session> {
    let Some(base) = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME")) else {
        return Ok(Session::default());
    };
    read_profile(&PathBuf::from(base).join("NoteBoard"))
}

fn read_json(path: &Path) -> io::Result<Value> {
    match fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e),
    }
}

fn string(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn restored_view(path: &Path, tab: &Value) -> View {
    let source =
        string(&tab["viewMode"]).or_else(|| string(&tab["readingState"]["mode"])) == Some("source");
    if source {
        return View::Source;
    }
    crate::tab::default_view(crate::format::FileFormat::for_path(path).kind)
}

fn system_dark() -> bool {
    #[cfg(windows)]
    {
        windows_registry::CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_u32("AppsUseLightTheme"))
            .is_ok_and(|value| value == 0)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn initial_theme(appearance: &Value, dark: bool) -> ThemeName {
    let explicit = string(&appearance["themeMode"]).filter(|m| *m != "system");
    let selected = explicit.or_else(|| {
        string(
            &appearance[if dark {
                "systemDarkTheme"
            } else {
                "systemLightTheme"
            }],
        )
    });
    match selected {
        Some("hu-po") => ThemeName::HuPo,
        Some("mo-ye") => ThemeName::MoYe,
        Some("chen-guang") => ThemeName::ChenGuang,
        _ if dark => ThemeName::MoYe,
        _ => ThemeName::ChenGuang,
    }
}

fn read_profile(profile: &Path) -> io::Result<Session> {
    let settings = read_json(&profile.join("settings.json"))?;
    let theme = initial_theme(&settings["appearance"], system_dark());
    let mut out = Session {
        theme,
        ..Session::default()
    };
    if settings["file"]["restoreSession"] == false {
        return Ok(out);
    }
    let state = read_json(&profile.join("session.json"))?;
    let Some(window) = state["windows"]
        .as_array()
        .and_then(|windows| windows.first())
    else {
        return Ok(out);
    };
    out.root = [&window["explorerRoot"], &window["explorerWorkspaceRoot"]]
        .into_iter()
        .filter_map(string)
        .map(PathBuf::from)
        .find(|p| p.is_dir());
    let layout = &window["layout"];
    out.sidebar_hidden = layout["explorerVisible"] == false;
    out.sidebar_width = layout["explorerWidth"]
        .as_f64()
        .filter(|w| w.is_finite() && *w > 0.)
        .map(|w| w as f32);
    // The old launcher resumes tabs in the background and leaves Home selected.
    let mut seen = HashSet::new();
    for (index, tab) in window["tabs"].as_array().into_iter().flatten().enumerate() {
        let key = string(&tab["key"]);
        // Older snapshots omitted sourcePath; an explicitly null sourcePath denotes a draft.
        let named = match tab.get("sourcePath") {
            Some(path) => string(path),
            None => key.filter(|k| !k.starts_with("untitled:")),
        };
        let (path, draft) = if let Some(p) = named {
            let p = PathBuf::from(p);
            if !p.is_file() {
                continue;
            }
            (p, None)
        } else {
            let Some(staged) = string(&tab["stagedPath"])
                .map(PathBuf::from)
                .filter(|p| p.is_file())
            else {
                continue;
            };
            let title = string(&tab["displayName"])
                .and_then(|s| Path::new(s).file_name())
                .or_else(|| staged.file_name())
                .unwrap_or_default();
            let mut name = PathBuf::from(title);
            if name.extension().is_none() {
                if let Some(ext) = staged.extension() {
                    name.set_extension(ext);
                }
            }
            // Disjoint virtual paths preserve distinct drafts even when their display titles match.
            (
                PathBuf::from(format!("untitled-{index}")).join(name),
                Some(staged),
            )
        };
        let identity = if draft.is_some() {
            path.clone()
        } else {
            // One moved or inaccessible file must not hide the other restored tabs.
            let Ok(key) = noteboard_workspace::file_key(&path) else {
                continue;
            };
            key
        };
        if !seen.insert(identity) {
            continue;
        }
        let view = restored_view(&path, tab);
        let reading = &tab["readingState"];
        let legacy_utf16 = (reading["kind"] == "code" || reading["mode"] == "source")
            .then(|| reading["selection"]["head"].as_u64())
            .flatten()
            .and_then(|o| usize::try_from(o).ok());
        out.tabs.push(SavedTab {
            path,
            view,
            restored_draft: draft,
            caret: 0,
            encoding: serde_json::from_value(tab["encoding"].clone()).ok(),
            legacy_utf16,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restores_originals_and_distinct_untitled_copies_without_writing_the_legacy_profile() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let named = root.join("研究.md");
        let draft = root.join("staged.nb");
        fs::write(&named, "中🪴文").unwrap();
        fs::write(&draft, "staged").unwrap();
        let snapshot = json!({"windows":[{"explorerRoot":root.join("moved"),"explorerWorkspaceRoot":root,"activeKey":"untitled:2","tabs":[
            {"key":named,"stagedPath":draft,"encoding":"utf16-le","viewMode":"source","readingState":{"kind":"markdown","mode":"source","selection":{"head":3}}},
            {"key":"untitled:1","displayName":"新文档","sourcePath":null,"stagedPath":draft},
            {"key":"untitled:2","displayName":"新文档","sourcePath":null,"stagedPath":draft},
            {"key":"gone","sourcePath":root.join("gone.md"),"stagedPath":draft}
        ]}]});
        let raw = snapshot.to_string();
        fs::write(root.join("session.json"), &raw).unwrap();
        let out = read_profile(root).unwrap();
        assert_eq!(out.tabs.len(), 3);
        assert_eq!(out.tabs[0].view, View::Source);
        assert_eq!(out.tabs[0].legacy_utf16, Some(3));
        assert_eq!(
            out.tabs[0].encoding,
            Some(noteboard_workspace::Encoding::Utf16Le)
        );
        assert_ne!(out.tabs[1].path, out.tabs[2].path);
        assert!(out.active.is_none());
        assert_eq!(out.root.as_deref(), Some(root));
        assert_eq!(out.tabs[0].path, named);
        assert!(out.tabs[0].restored_draft.is_none());
        assert_eq!(fs::read_to_string(&draft).unwrap(), "staged");
        assert_eq!(out.tabs[2].restored_draft.as_ref(), Some(&draft));
        assert_eq!(out.tabs[2].path.extension().unwrap(), "nb");
        assert_eq!(fs::read_to_string(root.join("session.json")).unwrap(), raw);
        fs::write(
            root.join("settings.json"),
            r#"{"file":{"restoreSession":false},"appearance":{"themeMode":"mo-ye"}}"#,
        )
        .unwrap();
        let disabled = read_profile(root).unwrap();
        assert!(disabled.tabs.is_empty());
        assert_eq!(disabled.theme, ThemeName::MoYe);
    }
}
