use super::*;
use crate::format::FileFormat;
use crate::tab::Tab;
use cpui::{Context, Offscreen};

#[test]
fn remapped_shortcuts_dispatch_in_the_native_panel_and_source_scopes() {
    let mut desktop = Desktop::new(vec![], false);
    let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Source));
    tab.ready_mut().unwrap().source.replace(0..0, "Alpha alpha");
    desktop.tabs.push(tab);
    desktop.active = Some(1);
    desktop.focus_editor = true;
    desktop.preferences.set_bindings_for_test(&[
        ("layout.explorer", &["Ctrl+F7", "Ctrl+F8"]),
        ("search.find", &[]),
        ("search.replace", &["Ctrl+F9"]),
        ("search.replaceAll", &["Ctrl+Enter"]),
        ("code.blankLine", &["Ctrl+Enter"]),
    ]);
    let mut context = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1080.0, 720.0, 1.0).unwrap();
    context.frame(&mut target, &mut desktop);
    let initial = desktop.sidebar_hidden;
    let key = |context: &mut Context,
               target: &mut Offscreen,
               desktop: &mut Desktop,
               shortcut: Shortcut| {
        context.input.command = shortcut.mods.ctrl;
        context.input.shortcuts.push(shortcut);
        if let cpui::KeyCode::Named(key) = shortcut.key {
            context.input.keys.push(key);
        }
        context.frame(target, desktop);
        context.input.command = false;
        context.frame(target, desktop);
    };
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command(Key::F7),
    );
    assert_eq!(desktop.sidebar_hidden, !initial);
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command(Key::F8),
    );
    assert_eq!(desktop.sidebar_hidden, initial);
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command('f'),
    );
    assert!(!desktop.search.open);
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command(Key::F9),
    );
    assert!(desktop.search.open && desktop.search.replace && desktop.search.focused);
    desktop.search.query = "alpha".into();
    desktop.search.replacement = "中".into();
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command(Key::Enter),
    );
    let source = &mut desktop.tab_mut(1).unwrap().ready_mut().unwrap().source;
    assert_eq!(source.text(), "中 中");
    assert!(source.undo());
    assert_eq!(source.text(), "Alpha alpha");

    desktop.search.open = false;
    desktop.search.focused = false;
    desktop.focus_editor = true;
    context.frame(&mut target, &mut desktop);
    key(
        &mut context,
        &mut target,
        &mut desktop,
        Shortcut::command(Key::Enter),
    );
    assert_eq!(
        desktop.active_tab().unwrap().ready().unwrap().source.text(),
        "Alpha alpha\n"
    );
}
