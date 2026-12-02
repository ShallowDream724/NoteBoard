use cpui::{Shortcut, Ui};

use crate::{
    app::Desktop,
    session::View,
    source::{DataAction, DataResult, DataScope},
    tab::{Tab, TabId},
};

impl Desktop {
    pub(super) fn active_data_format(&self) -> Option<(TabId, DataAction)> {
        let tab = self
            .active_tab()
            .filter(|tab| tab.view == View::Source && !tab.parked)?;
        let action = DataAction::format_for(tab.ready()?.source.language())?;
        Some((tab.id, action))
    }

    pub(super) fn source_data_menu(&mut self, ui: &mut Ui<'_>) {
        let Some((id, format)) = self.active_data_format() else {
            return;
        };
        let busy = self.files.busy || self.saving.contains(&id) || self.save_dialog.is_some();
        let format_button = ui
            .menu_item(format.label())
            .disabled(busy)
            .shortcut(Shortcut::command('l').alt())
            .clicked();
        let minify_button = matches!(format, DataAction::FormatJson)
            && ui
                .menu_item(DataAction::MinifyJson.label())
                .disabled(busy)
                .shortcut(Shortcut::command('m').alt())
                .clicked();
        ui.menu_separator();
        if format_button {
            self.request_source_data_format(id, format, DataScope::Document, ui);
        } else if minify_button {
            self.request_source_data_format(id, DataAction::MinifyJson, DataScope::Document, ui);
        }
    }

    pub(super) fn source_data_shortcuts(&mut self, ui: &mut Ui<'_>) -> bool {
        if self.files.focused || (self.search.open && self.search.focused) {
            return false;
        }
        let Some((id, format)) = self.active_data_format() else {
            return false;
        };
        let format_pressed = self.preferences.shortcut(ui, "json.format");
        let minify_pressed = matches!(format, DataAction::FormatJson)
            && self.preferences.shortcut(ui, "json.minify");
        let validate_pressed = matches!(format, DataAction::FormatJson)
            && self.preferences.shortcut(ui, "json.validate");
        if format_pressed {
            self.request_source_data_format(id, format, DataScope::SelectionOrDocument, ui);
        } else if minify_pressed {
            self.request_source_data_format(
                id,
                DataAction::MinifyJson,
                DataScope::SelectionOrDocument,
                ui,
            );
        } else if validate_pressed {
            self.request_source_data_format(
                id,
                DataAction::ValidateJson,
                DataScope::SelectionOrDocument,
                ui,
            );
        }
        format_pressed || minify_pressed || validate_pressed
    }

    pub(super) fn request_source_data_format(
        &mut self,
        id: TabId,
        action: DataAction,
        scope: DataScope,
        ui: &Ui<'_>,
    ) {
        if !self.can_edit_source_format(id, !matches!(action, DataAction::ValidateJson)) {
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
            Some(Ok(result)) => {
                self.report(
                    match result {
                        DataResult::Changed => "已更新格式",
                        DataResult::Unchanged => "当前格式已符合要求",
                        DataResult::Valid => "JSON 格式校验通过",
                    },
                    false,
                );
                self.focus_editor |= matches!(result, DataResult::Changed);
                ui.request_repaint();
            }
            Some(Err(error)) => {
                self.report(error, true);
                ui.request_repaint();
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen, accesskit::Role};
    use std::time::{Duration, Instant};

    use crate::{
        format::{FileFormat, FileKind},
        palette::ThemeName,
    };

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
