use crate::{Palette, diagram_templates, source::SourceEditor};
use cpui::{Align, ButtonVariant, CursorIcon, IconName, Rect, Side, Style, Ui};
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) enum Mode {
    #[default]
    Split,
    Source,
    Preview,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{format::FileFormat, tab::Tab};

    #[test]
    fn template_replaces_one_file_in_one_undoable_edit_and_follows_its_extension() {
        let mut tab = Tab::draft(3, FileFormat::for_path(Path::new("草稿.ig")));
        let loaded = tab.ready_mut().unwrap();
        let original = "type: list\ntitle: 我自己的图\n";
        loaded.source.replace(0..0, original);
        loaded.source.mark_saved();
        let template = &diagram_templates::templates()[1].source;
        let diagram = loaded.diagram.as_mut().unwrap();
        diagram.mode = Mode::Preview;
        diagram.apply(Control::Template(template), &mut loaded.source);
        assert!(diagram.mode == Mode::Split);
        assert_eq!(loaded.source.text(), *template);
        assert_eq!(loaded.source.caret(), template.len());
        assert!(loaded.source.undo());
        assert_eq!(loaded.source.text(), original);
        assert!(loaded.source.is_saved());
        tab.relocate("普通.js".into());
        assert!(tab.ready().unwrap().diagram.is_none());
        tab.relocate("图.mmd".into());
        assert!(tab.ready().unwrap().diagram.as_ref().unwrap().mode == Mode::Split);
        assert_eq!(tab.ready().unwrap().source.text(), original);
    }
}

impl Mode {
    pub fn next(self) -> Self {
        match self {
            Self::Split => Self::Source,
            Self::Source => Self::Preview,
            Self::Preview => Self::Split,
        }
    }
}

pub(crate) enum Control {
    Mode(Mode),
    Template(&'static str),
}

pub(crate) struct DiagramEditor {
    pub mode: Mode,
    fraction: f32,
    drag: Option<(f32, f32)>,
    snapshot: Option<(u64, Arc<str>)>,
    pending: Option<(u64, Instant)>,
    preparing: Option<mpsc::Receiver<(u64, Arc<str>)>>,
    preview: crate::rich::DiagramView,
}

impl Default for DiagramEditor {
    fn default() -> Self {
        Self {
            mode: Mode::Split,
            fraction: 0.5,
            drag: None,
            snapshot: None,
            pending: None,
            preparing: None,
            preview: Default::default(),
        }
    }
}

impl DiagramEditor {
    pub fn suspend(&mut self) {
        self.snapshot = None;
        self.preparing = None;
        self.pending = None;
        self.drag = None;
    }

    fn update_snapshot(&mut self, ui: &mut Ui<'_>, source: &SourceEditor) {
        let revision = source.revision();
        if let Some(task) = &self.preparing {
            match task.try_recv() {
                Ok((version, text)) if version == revision => {
                    self.snapshot = Some((version, text));
                    self.preparing = None;
                    self.pending = None;
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => self.preparing = None,
            }
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|(last, _)| *last == revision)
        {
            return;
        }
        let now = Instant::now();
        let (last, since) = self.pending.get_or_insert((revision, now));
        if *last != revision {
            (*last, *since) = (revision, now);
        }
        let deadline = *since + Duration::from_millis(160);
        if self.snapshot.is_some() && now < deadline {
            ui.request_repaint_after(deadline - now);
            return;
        }
        let rope = source.text_rope();
        if rope.len_bytes() <= 256 * 1024 {
            self.snapshot = Some((revision, Arc::from(source.text())));
            self.pending = None;
            return;
        }
        // Flatten a persistent snapshot off the UI thread. A newer edit or a
        // closed tab can discard the result without blocking either thread.
        let (send, receive) = mpsc::channel();
        let (rope, wake) = (rope.clone(), ui.waker());
        std::thread::spawn(move || {
            if send.send((revision, Arc::from(rope.to_string()))).is_ok() {
                wake.wake();
            }
        });
        self.preparing = Some(receive);
    }

    pub fn apply(&mut self, control: Control, source: &mut SourceEditor) {
        self.drag = None;
        match control {
            Control::Mode(mode) => {
                self.mode = mode;
                if mode == Mode::Source {
                    self.suspend();
                }
            }
            Control::Template(text) => {
                source.replace(0..source.text_rope().len_bytes(), text);
                source.select_range(text.len()..text.len());
                self.reveal_source();
            }
        }
    }

    pub fn reveal_source(&mut self) {
        if self.mode == Mode::Preview {
            self.mode = Mode::Split;
        }
    }

    pub fn controls(&self, ui: &mut Ui<'_>, language: &str, busy: bool) -> (bool, Option<Control>) {
        let mut action = None;
        for (mode, icon, label) in [
            (Mode::Split, IconName::PanelRight, "双栏分屏"),
            (Mode::Source, IconName::Code, "仅源码"),
            (Mode::Preview, IconName::Eye, "仅预览"),
        ] {
            let variant = if mode == self.mode {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            };
            if ui
                .button(label)
                .variant(variant)
                .small()
                .icon(icon)
                .icon_only()
                .aria_label(label)
                .tooltip(label)
                .disabled(busy)
                .clicked()
            {
                action = Some(Control::Mode(mode));
            }
        }
        if language != "infographic" {
            return (false, action);
        }
        let anchor = ui
            .button("模板")
            .aria_label("选择信息图模板")
            .small()
            .ghost()
            .disabled(busy)
            .response();
        let open = ui
            .popover(&anchor)
            .side(Side::Top)
            .align(Align::End)
            .w(195.0)
            .children(|ui| {
                for template in diagram_templates::templates() {
                    if ui.menu_item(&template.label).clicked() {
                        action = Some(Control::Template(&template.source));
                        ui.close_popover();
                    }
                }
            })
            .is_some();
        (open, action)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        source: &mut SourceEditor,
        language: &str,
        palette: Palette,
        width: f32,
        height: f32,
        focus: bool,
        document: Option<&Path>,
    ) {
        const HANDLE: f32 = 7.;
        let space = (width - HANDLE).max(2.);
        let source_width = if self.mode == Mode::Split {
            (space * self.fraction).round()
        } else {
            width
        };
        ui.row().size(width, height).children(|ui| {
            if self.mode != Mode::Preview {
                ui.key("diagram-source", |ui| {
                    source.show(ui, palette, source_width, height, focus)
                });
            }
            if self.mode == Mode::Split {
                let handle = ui
                    .canvas(HANDLE, height)
                    .aria_label("调整图表分屏宽度")
                    .paint(|p| {
                        p.rect(
                            Rect::new((HANDLE - 1.) / 2., 0., 1., height),
                            palette.border,
                        );
                    });
                let input = ui.input();
                if handle.double_clicked() {
                    self.fraction = 0.5;
                    self.drag = None;
                    ui.request_repaint();
                } else if handle.hovered() && input.pressed {
                    self.drag = input.pointer.map(|(x, _)| (x, self.fraction));
                } else if !input.down || input.cancel {
                    self.drag = None;
                } else if let (Some((origin, fraction)), Some((x, _))) = (self.drag, input.pointer)
                {
                    self.fraction = (fraction + (x - origin) / space).clamp(0.18, 0.82);
                    ui.request_repaint();
                }
                if handle.hovered() || self.drag.is_some() {
                    ui.set_cursor(CursorIcon::ResizeHorizontal);
                }
            }
            if self.mode != Mode::Source {
                let w = if self.mode == Mode::Split {
                    space - source_width
                } else {
                    width
                };
                ui.key("diagram-preview", |ui| {
                    ui.container(Style::column().size(w, height).overflow_hidden())
                        .children(|ui| {
                            if source.text_rope().len_bytes() > super::rich::DIAGRAM_QUEUE_BYTES {
                                self.suspend();
                                ui.text("图表超出预览容量，可继续编辑源码。").muted();
                                return;
                            }
                            self.update_snapshot(ui, source);
                            if let Some((_, text)) = &self.snapshot {
                                crate::rich::standalone_diagram(
                                    ui,
                                    language,
                                    text,
                                    palette,
                                    height,
                                    document,
                                    &mut self.preview,
                                );
                            } else {
                                ui.text("正在准备图表预览…").muted();
                            }
                        })
                });
            }
        });
    }
}
