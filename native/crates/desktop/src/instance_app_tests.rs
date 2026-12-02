use super::*;
use cpui::{App, Context, Offscreen};

struct LaunchFrame(Desktop);

impl App for LaunchFrame {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.0.begin_frame(ui);
    }
}

#[test]
fn second_launch_reuses_the_loaded_tab_with_its_unsaved_source() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("工作中的正文.md");
    std::fs::write(&path, "磁盘原文").unwrap();
    let mut desktop = Desktop::new(vec![], false);
    // Keep this isolated test off the global session and recovery paths.
    desktop.startup_paths = None;
    let id = desktop.register_file(&path).unwrap();
    let draft = Tab::draft(id, FileFormat::for_path(&path));
    let tab = desktop.tab_mut(id).unwrap();
    tab.content = draft.content;
    tab.ready_mut()
        .unwrap()
        .source
        .replace(0..0, "未保存的正文");

    let inbox = crate::instance::Inbox::default();
    assert!(inbox.push(vec![path.clone()], 100).is_ok());
    assert!(!inbox.close_when_idle());
    desktop.attach_instance(inbox.clone());
    let mut frame = LaunchFrame(desktop);
    let mut context = Context::new(ThemeName::ChenGuang.theme());
    let mut offscreen = Offscreen::new(800.0, 560.0, 1.0).unwrap();
    context.frame(&mut offscreen, &mut frame);

    assert_eq!(frame.0.tabs.len(), 1);
    assert_eq!(frame.0.active, Some(id));
    let reopened = frame.0.active_tab().unwrap();
    assert!(reopened.dirty());
    assert_eq!(reopened.ready().unwrap().source.text(), "未保存的正文");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "磁盘原文");
    assert!(inbox.close_when_idle());
    assert!(inbox.push(vec![path], 100).is_err());
}
