use cpui::Ui;

use crate::{
    app::Desktop,
    session::View,
    source::{DataAction, DataResult, DataScope},
    tab::{Tab, TabId},
};

impl Desktop {
    pub(super) fn active_source_actions(
        &self,
    ) -> Option<(
        TabId,
        impl Iterator<Item = (DataAction, &'static str)> + use<>,
    )> {
        let tab = self
            .active_tab()
            .filter(|tab| tab.view == View::Source && !tab.parked)?;
        let language = tab.ready()?.source.language();
        let format = DataAction::format_for(language);
        let minify =
            matches!(format, Some(DataAction::FormatJson)).then_some(DataAction::MinifyJson);
        let validate = DataAction::validate_for(language);
        let actions = [
            (format, "json.format"),
            (minify, "json.minify"),
            (validate, "json.validate"),
        ];
        Some((
            tab.id,
            actions
                .into_iter()
                .filter_map(|(action, shortcut)| action.map(|action| (action, shortcut))),
        ))
    }

    pub(super) fn source_data_menu(&mut self, ui: &mut Ui<'_>) {
        let Some((id, actions)) = self.active_source_actions() else {
            return;
        };
        let busy = self.files.busy || self.saving.contains(&id) || self.save_dialog.is_some();
        let mut shown = false;
        let mut selected = None;
        for (action, shortcut) in actions {
            shown = true;
            let item = ui.menu_item(action.label()).disabled(busy);
            let item = if let Some(binding) = self.preferences.bindings().first(shortcut) {
                item.shortcut(binding)
            } else {
                item
            };
            if item.clicked() {
                selected = Some(action);
            }
        }
        if shown {
            ui.menu_separator();
        }
        if let Some(action) = selected {
            self.request_source_data_format(id, action, DataScope::Document, ui);
        }
    }

    pub(super) fn source_data_shortcuts(&mut self, ui: &mut Ui<'_>) -> bool {
        if self.files.focused || (self.search.open && self.search.focused) {
            return false;
        }
        let Some((id, actions)) = self.active_source_actions() else {
            return false;
        };
        for (action, shortcut) in actions {
            if self.preferences.shortcut(ui, shortcut) {
                self.request_source_data_format(id, action, DataScope::SelectionOrDocument, ui);
                return true;
            }
        }
        false
    }

    pub(super) fn request_source_data_format(
        &mut self,
        id: TabId,
        action: DataAction,
        scope: DataScope,
        ui: &Ui<'_>,
    ) {
        if !self.can_edit_source_format(id, !matches!(action, DataAction::Validate(_))) {
            return;
        }
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
            return;
        };
        match loaded.source.request_data_action(action, scope, ui.waker()) {
            Ok(()) => self.report(format!("正在{}…", action.label()), false),
            Err(error) => self.report(error, true),
        }
    }

    pub(super) fn source_data_results(&mut self, ui: &mut Ui<'_>) {
        if self.files.busy || self.quitting {
            return;
        }
        let mut active_result = None;
        for tab in &mut self.tabs {
            if tab.parked || self.saving.contains(&tab.id) {
                continue;
            }
            let Some(loaded) = tab.ready_mut() else {
                continue;
            };
            if loaded.block.is_some() {
                continue;
            }
            let result = loaded.source.complete_data_action();
            if self.active == Some(tab.id) {
                active_result = result;
            }
        }
        match active_result {
            Some(Ok(DataResult::Changed)) => {
                self.report("已更新格式", false);
                self.focus_editor = true;
            }
            Some(Ok(DataResult::Unchanged)) => self.report("当前格式已符合要求", false),
            Some(Ok(DataResult::Valid(message))) => self.report(message, false),
            Some(Ok(DataResult::Invalid(error))) => {
                self.report(error, true);
                self.focus_editor = true;
            }
            Some(Err(error)) => self.report(error, true),
            None => return,
        }
        ui.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen, Shortcut, accesskit::Role};
    use std::time::{Duration, Instant};

    use crate::{
        format::{FileFormat, FileKind},
        palette::ThemeName,
    };

    #[test]
    fn native_syntax_shortcut_checks_document_and_selection_without_editing() {
        let directory = tempfile::tempdir().unwrap();
        for (extension, original, valid, language) in [
            ("json", "{\"标题\":[1,2],\"错误\":@}", "[1,2]", "JSON"),
            ("yaml", "标题: [1,2]\r\n错误: [1, }", "[1,2]", "YAML"),
            ("xml", "<r>标题<a/></x>", "<a/>", "XML"),
        ] {
            let path = directory.path().join(format!("sample.{extension}"));
            std::fs::write(&path, original).unwrap();
            let mut desktop = Desktop::new(vec![path.clone()], false);
            let mut context = Context::new(ThemeName::ChenGuang.theme());
            let mut offscreen = Offscreen::new(1000.0, 720.0, 1.0).unwrap();
            let mut wait_for = |desktop: &mut Desktop, ready: &dyn Fn(&Desktop) -> bool| {
                let deadline = Instant::now() + Duration::from_secs(8);
                while !ready(desktop) {
                    assert!(
                        Instant::now() < deadline,
                        "{language}: {:?}",
                        desktop.status
                    );
                    context.frame(&mut offscreen, desktop);
                    std::thread::sleep(Duration::from_millis(3));
                }
            };
            wait_for(&mut desktop, &|desktop| {
                desktop.active_tab().and_then(Tab::ready).is_some()
            });

            let id = desktop.active.unwrap();
            let source = &desktop.tab(id).unwrap().ready().unwrap().source;
            let revision = source.revision();
            assert!(!desktop.tab(id).unwrap().dirty());
            let mut check = |desktop: &mut Desktop, expected: &str, error: bool| {
                context.input.shortcuts.push(Shortcut::command('j').alt());
                context.frame(&mut offscreen, desktop);
                let deadline = Instant::now() + Duration::from_secs(8);
                while !desktop.status.as_ref().is_some_and(|(message, is_error)| {
                    message.starts_with(expected) && *is_error == error
                }) {
                    assert!(
                        Instant::now() < deadline,
                        "{language}: {:?}",
                        desktop.status
                    );
                    context.frame(&mut offscreen, desktop);
                    std::thread::sleep(Duration::from_millis(3));
                }
            };
            check(&mut desktop, &format!("校验 {language}失败"), true);
            let source = &mut desktop.tab_mut(id).unwrap().ready_mut().unwrap().source;
            let error_token = &original[source.selection()];
            match language {
                "JSON" => assert_eq!(error_token, "@"),
                "YAML" => assert_eq!(error_token, "}"),
                "XML" => assert!(source.selection().start >= original.find("</x>").unwrap()),
                _ => unreachable!(),
            }
            let start = original.find(valid).unwrap();
            source.select_range(start..start + valid.len());
            check(&mut desktop, &format!("{language} 格式校验通过"), false);
            let source = &mut desktop.tab_mut(id).unwrap().ready_mut().unwrap().source;
            assert_eq!(source.selection(), start..start + valid.len());
            assert_eq!(source.revision(), revision);
            assert_eq!(source.text(), original);
            assert!(!source.undo());
            assert!(!desktop.tab(id).unwrap().dirty());
            assert_eq!(std::fs::read(&path).unwrap(), original.as_bytes());
        }
    }

    #[test]
    fn native_controls_format_documents_and_replace_selected_fragments() {
        let mut desktop = Desktop::new(vec![], false);
        let original = "{\"num\":1e999,\"num\":2,\"arr\": [1, 2]}";
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Source));
        let source = &mut tab.ready_mut().unwrap().source;
        source.set_language("json");
        source.replace(0..0, original);
        desktop.tabs.push(tab);
        desktop.active = Some(1);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut offscreen = Offscreen::new(1000.0, 720.0, 1.0).unwrap();
        context.frame(&mut offscreen, &mut desktop);
        let click =
            |context: &mut Context, target: &mut Offscreen, desktop: &mut Desktop, label: &str| {
                let tree = context.accessibility();
                let rect = tree
                    .nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.label() == Some(label)
                            && matches!(node.role(), Role::Button | Role::MenuItem))
                        .then(|| node.bounds())
                        .flatten()
                    })
                    .unwrap_or_else(|| panic!("could not find {label}"));
                context.input.pointer = Some((
                    ((rect.x0 + rect.x1) * 0.5) as f32,
                    ((rect.y0 + rect.y1) * 0.5) as f32,
                ));
                context.input.pressed = true;
                context.input.down = true;
                context.frame(target, desktop);
                context.input.down = false;
                context.input.released = true;
                context.frame(target, desktop);
                context.frame(target, desktop);
            };
        let wait_for_format =
            |context: &mut Context, target: &mut Offscreen, desktop: &mut Desktop| {
                let limit = Instant::now() + Duration::from_secs(5);
                while !desktop
                    .status
                    .as_ref()
                    .is_some_and(|(status, _)| status == "已更新格式")
                {
                    assert!(Instant::now() < limit, "{:?}", desktop.status);
                    context.frame(target, desktop);
                    std::thread::sleep(Duration::from_millis(3));
                }
            };

        click(&mut context, &mut offscreen, &mut desktop, "更多操作");
        click(&mut context, &mut offscreen, &mut desktop, "格式化 JSON");
        wait_for_format(&mut context, &mut offscreen, &mut desktop);
        let source = &mut desktop.tab_mut(1).unwrap().ready_mut().unwrap().source;
        let pretty = source.text();
        assert!(pretty.contains("\n  \"num\": 1e999,"));
        assert!(pretty.contains("\n  \"num\": 2,"));
        let start = pretty.find('[').unwrap();
        let end = pretty.find(']').unwrap() + 1;
        source.select_range(start..end);
        context.input.shortcuts.push(Shortcut::command('m').alt());
        context.frame(&mut offscreen, &mut desktop);
        wait_for_format(&mut context, &mut offscreen, &mut desktop);
        let source = &mut desktop.tab_mut(1).unwrap().ready_mut().unwrap().source;
        assert_eq!(source.selection(), start..start + 5);
        assert_eq!(
            source.text(),
            format!("{}[1,2]{}", &pretty[..start], &pretty[end..])
        );
        assert!(source.undo());
        assert_eq!(source.text(), pretty);
        assert_eq!(source.selection(), start..end);

        let fragment = "<r><child/><p>hello <b>world</b> !</p></r>";
        let before = format!("before {fragment} after");
        source.set_language("xml");
        source.replace(0..pretty.len(), &before);
        source.select_range(7..7 + fragment.len());
        desktop.status = None;
        context.input.shortcuts.push(Shortcut::command('p').shift());
        context.frame(&mut offscreen, &mut desktop);
        context.frame(&mut offscreen, &mut desktop);
        context.input.text.push_str("格式化选中的 XML");
        context.frame(&mut offscreen, &mut desktop);
        context.frame(&mut offscreen, &mut desktop);
        context.input.keys.push(cpui::Key::Enter);
        context.frame(&mut offscreen, &mut desktop);
        wait_for_format(&mut context, &mut offscreen, &mut desktop);
        let source = &mut desktop.tab_mut(1).unwrap().ready_mut().unwrap().source;
        assert_eq!(
            source.text(),
            "before <r>\n  <child/>\n  <p>hello <b>world</b> !</p>\n</r>\n after"
        );
        assert!(source.undo());
        assert_eq!(source.text(), before);
        assert_eq!(source.selection(), 7..7 + fragment.len());
    }
}
