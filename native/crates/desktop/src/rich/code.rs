use std::{
    cell::RefCell,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

use super::{Draw, RichAction, editing, glyphs::Glyph};
use crate::{Palette, shell::disclosure, source::SourceEditor};
use cpui::{IconName, Key, Ui};

struct Language {
    id: &'static str,
    label: &'static str,
    aliases: &'static [&'static str],
}
const LANGUAGES: &[Language] = include!(concat!(env!("OUT_DIR"), "/code_languages.rs"));

struct State {
    source: SourceEditor,
    version: u64,
    picker: LanguagePicker,
    copied: Option<Instant>,
    reported: Option<Range<usize>>,
    syntax_version: Option<u64>,
}

impl Draw<'_, '_> {
    pub(super) fn fenced_code(
        &mut self,
        ui: &mut Ui<'_>,
        text: &str,
        language: &str,
        read_only: bool,
    ) {
        let p = self.content.palette;
        let fence = self
            .path
            .is_empty()
            .then(|| Fence::parse(self.raw))
            .flatten();
        let readonly = read_only || (fence.is_none() && self.block.node.is_none());
        // Use the original bytes whenever the fence itself supplies the text. This
        // preserves CRLF, mixed endings and the exact info string on visual edits.
        let code = fence.as_ref().map_or(text, |f| &self.raw[f.body.clone()]);
        let state = ui.local("editable-fence", || {
            Rc::new(RefCell::new(State {
                source: SourceEditor::new(code),
                version: self.version,
                picker: LanguagePicker::default(),
                copied: None,
                reported: None,
                syntax_version: None,
            }))
        });
        let mut state = state.borrow_mut();
        if state.version != self.version {
            if state.source.text_rope() != code {
                let caret = state.source.caret();
                state.source = SourceEditor::new(code);
                let mut at = caret.min(code.len());
                while !code.is_char_boundary(at) {
                    at -= 1;
                }
                state.source.select_range(at..at);
                state.reported = None;
            }
            state.version = self.version;
        }
        let id = if language.is_empty() {
            "plaintext"
        } else {
            language
        };
        let known = LANGUAGES.iter().find(|v| {
            v.id.eq_ignore_ascii_case(id) || v.aliases.iter().any(|a| a.eq_ignore_ascii_case(id))
        });
        if state.syntax_version != Some(self.version) {
            state.source.set_fence_language(
                known.map_or(id, |lang| lang.id),
                language.is_empty().then_some(code),
            );
            state.syntax_version = Some(self.version);
        }
        let mut display = self.disclosures.get(self.block.range.start, &self.path);
        let expanded = display.expanded.unwrap_or(true);
        let mut wrap = display.code_wrap.unwrap_or(true);
        let mut changed_view = false;
        let mut change = None;
        ui.column()
            .w_fill()
            .p(1)
            .gap(0)
            .rounded(6)
            .border(1, p.border)
            .bg(p.code_surface)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(38)
                    .px(8)
                    .gap(3)
                    .items_center()
                    .rounded(5)
                    .bg(p.bar)
                    .children(|ui| {
                        let expand_label = if expanded {
                            "折叠代码块"
                        } else {
                            "展开代码块"
                        };
                        let turn = disclosure::turn(ui, expanded);
                        if header_icon(ui, p, expand_label, HeaderIcon::Disclosure(turn)) {
                            display.expanded = Some(!expanded);
                            changed_view = true;
                        }
                        let label = known.map_or(id, |v| v.label);
                        if readonly {
                            ui.text(label)
                                .font_semibold()
                                .text_size(12)
                                .text_color(p.code_language);
                        } else if let Some(chosen) =
                            language_picker(ui, p, label, known.map(|v| v.id), &mut state.picker)
                        {
                            if language.is_empty() || known.map(|v| v.id) != Some(chosen) {
                                change = Some(Edit::Language(chosen));
                            }
                        }
                        ui.spacer();
                        let clear = p.bar.alpha(0.);
                        if header_icon(ui, p, "自动换行", HeaderIcon::Wrap(wrap)) {
                            wrap = !wrap;
                            display.code_wrap = Some(wrap);
                            changed_view = true;
                        }
                        let copied = state
                            .copied
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                        if self.corner_inset() > 0.0 {
                            ui.row().w(self.corner_inset()).children(|_| {});
                        }
                        let copy = ui
                            .button(if copied { "已复制" } else { "复制" })
                            .icon(if copied {
                                IconName::Check
                            } else {
                                IconName::Copy
                            })
                            .ghost()
                            .metrics(26., 6., 4., 12., 13.)
                            .colors(
                                clear,
                                p.hover,
                                p.active,
                                if copied {
                                    cpui::Color::hex(0x16a34a)
                                } else {
                                    p.muted
                                },
                                p.ink,
                            )
                            .aria_label("复制代码内容")
                            .tooltip("复制代码内容")
                            .response();
                        if self.path.is_empty() {
                            let rect = copy.rect();
                            self.block_markers.align(rect.x, rect.y + rect.h * 0.5);
                        }
                        if copy.clicked() {
                            ui.copy_text(code);
                            state.copied = Some(Instant::now());
                            ui.request_repaint_after(Duration::from_secs(2));
                        }
                    });
                if display.expanded.unwrap_or(true) {
                    ui.row().w_fill().h(1.).bg(p.border).children(|_| {});
                    let source = &mut state.source;
                    source.configure_fence(self.content.presentation.mono_size, wrap, readonly);
                    let max_height = (ui.window_size().1 - 136.).max(160.);
                    let height = source.fence_height(max_height);
                    let before = source.revision();
                    let mut colors = p;
                    colors.paper = p.code_surface;
                    colors.sidebar = p.code_surface;
                    let width = ui.available_width();
                    source.show(ui, colors, width, height, false);
                    if !readonly && let Some(range) = source.context_selection() {
                        self.editor.code_context = if let Some(fence) = &fence {
                            let start = self.block.range.start + fence.body.start;
                            Some(start + range.start..start + range.end)
                        } else {
                            // Native code is escaped in the document. Use its text span.
                            let mut path = self.path.clone();
                            path.push(0);
                            self.block.source_byte_at(&path, range.start)
                                .zip(self.block.source_byte_at(&path, range.end))
                                .map(|(start, end)| start..end)
                        };
                    }
                    if (source.fence_height(max_height) - height).abs() > 0.5 {
                        ui.request_repaint();
                    }
                    if before != source.revision() && !readonly {
                        change = Some(Edit::Body(source.text()));
                        state.reported = None;
                    } else if !readonly
                        && source.comparison_focused()
                        && let Some(f) = &fence
                    {
                        let selection = source.selection();
                        if state.reported.as_ref() != Some(&selection) && self.action.is_none() {
                            let start = self.block.range.start + f.body.start;
                            *self.action = Some(RichAction::MoveSelection(
                                start + selection.start..start + selection.end,
                            ));
                            state.reported = Some(selection);
                        }
                    }
                }
            });
        if changed_view {
            *self.disclosures.edit(self.block.range.start, &self.path) = display;
            ui.request_repaint();
        }
        if let Some(edit) = change {
            *self.action = if let Some(fence) = fence {
                Some(fence.patch(self.raw, self.block.range.start, edit))
            } else {
                editing::rewrite_node(self.block, &self.path, |node| match edit {
                    Edit::Body(value) => editing::set_text(node, &value.replace("\r\n", "\n")),
                    Edit::Language(lang) => node["attrs"]["language"] = lang.into(),
                })
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::{Document, Format};

    #[test]
    fn code_is_edited_in_the_note_and_view_toggles_do_not_write_source() {
        struct Note(RichView, Document);
        impl App for Note {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if let Some(RichAction::Replace { range, replacement }) = self.0.show(
                    ui,
                    &self.1,
                    self.1.revision(),
                    0,
                    0,
                    ThemeName::ChenGuang.palette(),
                    520.,
                    None,
                ) {
                    self.1.replace(range, &replacement).unwrap();
                }
            }
        }
        let raw = "前文\r\n\r\n~~~python\r\nprint(3)\r\n~~~\r\n\r\n::: explain\r\n\r\n代码说明。\r\n\r\n:::\r\n\r\n后文";
        let mut note = Note(RichView::new(), Document::open(Format::Markdown, raw));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut image = Offscreen::new(840., 520., 1.).unwrap();
        for _ in 0..5 {
            cx.frame(&mut image, &mut note);
        }
        let tree = cx.accessibility();
        let bounds = |label: &str| {
            tree.nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap()
        };
        let badge = bounds("补充说明");
        assert!(badge.x0 >= bounds("自动换行").x1 && badge.x1 <= bounds("复制代码内容").x0);
        let click = |cx: &mut Context, image: &mut Offscreen, note: &mut Note, name: &str| {
            let rect = cx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| (n.label() == Some(name)).then(|| n.bounds()).flatten())
                .unwrap();
            cx.input.pointer = Some((
                ((rect.x0 + rect.x1) / 2.) as f32,
                ((rect.y0 + rect.y1) / 2.) as f32,
            ));
            cx.input.down = true;
            cx.input.pressed = true;
            cx.frame(image, note);
            cx.input.down = false;
            cx.input.released = true;
            for _ in 0..3 {
                cx.frame(image, note);
            }
        };
        click(&mut cx, &mut image, &mut note, "自动换行");
        click(&mut cx, &mut image, &mut note, "折叠代码块");
        assert!(
            !cx.accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("代码内容"))
        );
        click(&mut cx, &mut image, &mut note, "展开代码块");
        assert_eq!(note.1.source(), raw);
        click(&mut cx, &mut image, &mut note, "代码内容");
        cx.input.text.push_str("中文");
        cx.frame(&mut image, &mut note);
        assert!(note.1.source().contains("print(3)中文"));
        assert!(note.1.undo());
        assert_eq!(note.1.source(), raw);
    }

    #[test]
    fn picker_arrows_override_a_stationary_pointer_and_reopening_resets_the_filter() {
        #[derive(Default)]
        struct Picker(LanguagePicker, Option<&'static str>);
        impl App for Picker {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if let Some(chosen) = language_picker(
                    ui,
                    ThemeName::ChenGuang.palette(),
                    "Python",
                    Some("python"),
                    &mut self.0,
                ) {
                    self.1 = Some(chosen);
                }
            }
        }
        let mut app = Picker::default();
        let mut theme = ThemeName::ChenGuang.theme();
        theme.motion = 0.;
        let mut cx = Context::new(theme);
        let mut frame = Offscreen::new(560., 420., 1.).unwrap();
        let center = |cx: &Context, name: &str| {
            let rect = cx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| (n.label() == Some(name)).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("missing {name}"));
            (
                ((rect.x0 + rect.x1) / 2.) as f32,
                ((rect.y0 + rect.y1) / 2.) as f32,
            )
        };
        let open = |cx: &mut Context, frame: &mut Offscreen, app: &mut Picker| {
            cx.input.pointer = Some(center(cx, "选择代码语言"));
            cx.input.down = true;
            cx.input.pressed = true;
            cx.frame(frame, app);
            cx.input.released = true;
            cx.input.down = false;
            for _ in 0..3 {
                cx.frame(frame, app);
            }
        };
        for _ in 0..3 {
            cx.frame(&mut frame, &mut app);
        }
        open(&mut cx, &mut frame, &mut app);
        cx.input.text.push_str("js");
        for _ in 0..2 {
            cx.frame(&mut frame, &mut app);
        }
        assert_eq!(app.0.results[0].label, "JavaScript");
        cx.input.pointer = Some(center(&cx, "JavaScript"));
        cx.frame(&mut frame, &mut app);
        cx.input.keys.push(Key::Down);
        for _ in 0..3 {
            cx.frame(&mut frame, &mut app);
        }
        cx.input.keys.push(Key::Enter);
        for _ in 0..3 {
            cx.frame(&mut frame, &mut app);
        }
        assert_eq!(app.1, Some("json"));
        open(&mut cx, &mut frame, &mut app);
        assert_eq!(app.0.results.len(), LANGUAGES.len());
        assert_eq!(app.0.choice, 0);
    }

    fn edit(raw: &str, edit: Edit) -> String {
        let mut doc = format!("前文\r\n\r\n{raw}\r\n\r\n后文");
        let offset = doc.find(raw).unwrap();
        let RichAction::Replace { range, replacement } =
            Fence::parse(raw).unwrap().patch(raw, offset, edit)
        else {
            unreachable!()
        };
        doc.replace_range(range, &replacement);
        doc
    }

    #[test]
    fn editing_preserves_fence_spelling_info_and_surrounding_bytes() {
        let raw = "~~~~  py\t numbered\r\nprint(1)\r\n~~~~  ";
        assert_eq!(
            edit(raw, Edit::Language("rust")),
            "前文\r\n\r\n~~~~  rust\t numbered\r\nprint(1)\r\n~~~~  \r\n\r\n后文"
        );
        assert_eq!(
            edit(raw, Edit::Body("x\r\ny\n".into())),
            "前文\r\n\r\n~~~~  py\t numbered\r\nx\r\ny\n\r\n~~~~  \r\n\r\n后文"
        );
    }

    #[test]
    fn empty_body_can_grow_and_literal_fences_stay_inside_code() {
        let raw = "~~~py\r\n~~~";
        assert_eq!(
            edit(raw, Edit::Body("x".into())),
            "前文\r\n\r\n~~~py\r\nx\r\n~~~\r\n\r\n后文"
        );
        assert_eq!(
            edit(raw, Edit::Body("  ~~~~\nx".into())),
            "前文\r\n\r\n~~~~~py\r\n  ~~~~\nx\r\n~~~~~\r\n\r\n后文"
        );
    }
}

enum HeaderIcon {
    Disclosure(f32),
    Wrap(bool),
}

fn header_icon(ui: &mut Ui<'_>, p: Palette, label: &str, icon: HeaderIcon) -> bool {
    let (width, size, pressed) = match icon {
        HeaderIcon::Disclosure(_) => (24., 12., None),
        HeaderIcon::Wrap(active) => (28., 14., Some(active)),
    };
    ui.key(("code-header", pressed.is_some()), |ui| {
        ui.stack().size(width, 26.).children(|ui| {
            let active = pressed == Some(true);
            let btn = ui
                .button("")
                .aria_label(label)
                .tooltip(label)
                .ghost()
                .w(width)
                .metrics(26., 0., 4., 12., size)
                .colors(
                    if active { p.active } else { p.bar.alpha(0.) },
                    p.hover,
                    p.active,
                    p.muted,
                    p.ink,
                );
            let response = match pressed {
                Some(value) => btn
                    .aria_value(if value { "开启" } else { "关闭" })
                    .response(),
                None => btn.response(),
            };
            let ink = if active {
                p.accent_strong
            } else if response.hovered() {
                p.ink
            } else {
                p.faint
            };
            ui.canvas(width, 26.).decorative().paint(|paint| {
                let rect = cpui::Rect::new((width - size) * 0.5, (26. - size) * 0.5, size, size);
                match icon {
                    HeaderIcon::Disclosure(turn) => disclosure::paint(paint, rect, ink, turn),
                    HeaderIcon::Wrap(_) => paint.bitmap(&Glyph::WrapText.bitmap(ink), rect),
                }
            });
            response.clicked()
        })
    })
}

#[derive(Default)]
struct LanguagePicker {
    query: String,
    results: Vec<&'static Language>,
    choice: usize,
    pointer: Option<(f32, f32)>,
}

impl LanguagePicker {
    fn filter(&mut self) {
        self.choice = 0;
        self.results.clear();
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            self.results.extend(LANGUAGES);
            return;
        }
        // Stable two-bucket search, like searchCodeLanguages. Keep catalogue
        // order within a bucket and never rebuild it on hover/scroll frames.
        let mut partial = Vec::new();
        for lang in LANGUAGES {
            let mut contains = false;
            let prefix = [lang.id, lang.label]
                .into_iter()
                .chain(lang.aliases.iter().copied())
                .any(|term| {
                    let term = term.to_lowercase();
                    contains |= term.contains(&q);
                    term.starts_with(&q)
                });
            if prefix {
                self.results.push(lang);
            } else if contains {
                partial.push(lang);
            }
        }
        self.results.extend(partial);
    }
}

fn language_picker(
    ui: &mut Ui<'_>,
    p: Palette,
    label: &str,
    current: Option<&str>,
    state: &mut LanguagePicker,
) -> Option<&'static str> {
    let anchor = ui
        .button(label)
        .menu_chevron()
        .ghost()
        .font_weight(cpui::FontWeight::SEMIBOLD)
        .metrics(26., 6., 4., 12., 12.)
        .colors(p.bar, p.hover, p.active, p.code_language, p.ink)
        .aria_label("选择代码语言")
        .response();
    if anchor.clicked() {
        state.query.clear();
        state.filter();
        state.pointer = ui.pointer();
    }
    ui.popover(&anchor)
        .compact()
        .w(210)
        .children(|ui| {
            const ROW: f32 = 33.;
            let search = ui.row().w_fill().h(30).px(4).items_center().children(|ui| {
                ui.text_input(&mut state.query)
                    .aria_label("搜索语言")
                    .placeholder("搜索语言 (如 js, py, ts)...")
                    .unframed()
                    .small()
                    .icon(IconName::Search)
                    .clearable()
                    .autofocus()
                    .w_fill()
                    .response()
            });
            ui.row().w_fill().h(1.).bg(p.border).children(|_| {});
            let reset = search.changed() || anchor.clicked();
            if search.changed() || state.results.is_empty() && state.query.is_empty() {
                state.filter();
            }
            let matches = &state.results;
            if matches.is_empty() {
                ui.row().w_fill().h(44.).center().children(|ui| {
                    ui.text("未找到匹配语言").text_size(12).muted();
                });
                return None;
            }
            let down = ui.key_pressed_on(&search, Key::Down) || ui.key_pressed(Key::Down);
            let up = ui.key_pressed_on(&search, Key::Up) || ui.key_pressed(Key::Up);
            if down {
                state.choice = (state.choice + 1) % matches.len();
            }
            if up {
                state.choice = (state.choice + matches.len() - 1) % matches.len();
            }
            let pointer = ui.pointer();
            let moved = state.pointer != pointer && !down && !up && !reset;
            state.pointer = pointer;
            let mut selected = search.submitted().then(|| matches[state.choice].id);
            let height = (matches.len() as f32 * ROW + 6.).min(220.);
            let (_, scroll) = ui
                .scroll()
                .w_fill()
                .h(height)
                .py(3.)
                .gap(1.)
                .scrollbar(cpui::Scrollbar::Auto)
                .children_with_response(|ui| {
                    for (index, v) in matches.iter().enumerate() {
                        let checked = current == Some(v.id);
                        let focused = state.choice == index;
                        let item = ui.key(v.id, |ui| {
                            ui.stack().w_fill().h(ROW - 1.).children(|ui| {
                                let fill = if focused {
                                    p.selected
                                } else if checked {
                                    p.hover
                                } else {
                                    p.bar
                                };
                                let item = ui
                                    .button("")
                                    .aria_label(v.label)
                                    .ghost()
                                    .w_fill()
                                    .metrics(ROW - 1., 0., 5., 12., 13.)
                                    .colors(fill, fill, p.active, p.ink, p.ink)
                                    .response();
                                ui.row()
                                    .w_fill()
                                    .h(ROW - 1.)
                                    .px(10)
                                    .items_center()
                                    .children(|ui| {
                                        let text = ui.text(v.label).text_size(12).text_color(p.ink);
                                        if checked {
                                            text.font_semibold();
                                            ui.spacer();
                                            ui.icon(IconName::Check).size(13.).text_color(p.accent);
                                        }
                                    });
                                item
                            })
                        });
                        if moved && item.hovered() && !focused {
                            state.choice = index;
                            ui.request_repaint();
                        }
                        if item.clicked() {
                            selected = Some(v.id);
                        }
                    }
                });
            if reset {
                ui.set_scroll_offset(&scroll, 0.);
            } else if up || down {
                let top = state.choice as f32 * ROW;
                let offset = ui.scroll_offset(&scroll);
                ui.set_scroll_offset(
                    &scroll,
                    offset.clamp((top + ROW + 6. - height).max(0.), top),
                );
            }
            if selected.is_some() {
                ui.close_popover();
            }
            selected
        })
        .flatten()
}

enum Edit {
    Language(&'static str),
    Body(String),
}

struct Fence {
    marker: u8,
    opening: usize,
    language: Range<usize>,
    body: Range<usize>,
    closing: Range<usize>,
}

impl Fence {
    fn parse(raw: &str) -> Option<Self> {
        let head = raw.split_once('\n')?.0;
        let marker = *head.as_bytes().first()?;
        if !matches!(marker, b'~' | 0x60) {
            return None;
        }
        let opening = head.bytes().take_while(|&b| b == marker).count();
        if opening < 3 {
            return None;
        }
        let tail = raw.trim_end_matches(['\r', '\n']);
        let close_line = tail.rfind('\n')? + 1;
        let close = tail[close_line..].trim_start_matches(' ');
        let closing_start = tail.len() - close.len();
        let close_len = close.bytes().take_while(|&b| b == marker).count();
        if closing_start - close_line > 3
            || close_len < opening
            || !close[close_len..].trim().is_empty()
        {
            return None;
        }
        let info = head[opening..].trim_start_matches([' ', '\t']);
        let lang = info.split_whitespace().next().unwrap_or_default();
        let start = head.len() - info.len();
        let body_start = head.len() + 1;
        let body_end = if close_line > body_start {
            let before = &raw[body_start..close_line];
            close_line - if before.ends_with("\r\n") { 2 } else { 1 }
        } else {
            body_start
        };
        Some(Self {
            marker,
            opening,
            language: start..start + lang.len(),
            body: body_start..body_end,
            closing: closing_start..closing_start + close_len,
        })
    }

    fn patch(&self, raw: &str, offset: usize, edit: Edit) -> RichAction {
        let replace = |r: Range<usize>, replacement: String| RichAction::Replace {
            range: offset + r.start..offset + r.end,
            replacement,
        };
        let text = match edit {
            Edit::Language(id) => return replace(self.language.clone(), id.into()),
            Edit::Body(text) => text,
        };
        let marker = char::from(self.marker);
        let required = text
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim_start_matches(' ');
                let run = trimmed.bytes().take_while(|&b| b == self.marker).count();
                (line.len() - trimmed.len() <= 3 && trimmed[run..].trim().is_empty())
                    .then_some(run + 1)
            })
            .max()
            .unwrap_or_default()
            .max(self.opening);
        let mut body = text;
        if self.body.end == raw[..self.closing.start].trim_end_matches(' ').len()
            && !body.is_empty()
        {
            body.push_str(if raw[..self.body.start].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            });
        }
        if required == self.opening {
            let (before, after) =
                noteboard_document::changed_ranges(&raw[self.body.clone()], &body);
            return replace(
                self.body.start + before.start..self.body.start + before.end,
                body[after].to_owned(),
            );
        }
        let mut result = raw.to_owned();
        if self.closing.len() < required {
            result.replace_range(self.closing.clone(), &marker.to_string().repeat(required));
        }
        result.replace_range(self.body.clone(), &body);
        result.replace_range(0..self.opening, &marker.to_string().repeat(required));
        replace(0..raw.len(), result)
    }
}
