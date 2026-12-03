use std::{
    cell::RefCell,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

use super::{Draw, RichAction, editing, glyphs::Glyph};
use crate::{Palette, source::SourceEditor};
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
    query: String,
    copied: Option<Instant>,
    choice: usize,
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
                query: String::new(),
                copied: None,
                choice: 0,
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
                    .h(34)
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
                        let disclosure = if expanded {
                            Glyph::Expanded
                        } else {
                            Glyph::Collapsed
                        };
                        if header_icon(ui, p, expand_label, disclosure, 12., None) {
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
                            language_picker(ui, p, label, known.map(|v| v.id), &mut state)
                        {
                            if language.is_empty() || known.map(|v| v.id) != Some(chosen) {
                                change = Some(Edit::Language(chosen));
                            }
                        }
                        ui.spacer();
                        let clear = p.bar.alpha(0.);
                        if header_icon(ui, p, "自动换行", Glyph::WrapText, 14., Some(wrap)) {
                            wrap = !wrap;
                            display.code_wrap = Some(wrap);
                            changed_view = true;
                        }
                        let copied = state
                            .copied
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                        if self.path.is_empty() && self.block_marker_inset > 0.0 {
                            ui.row().w(self.block_marker_inset).children(|_| {});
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
                            self.code_marker_edge = Some((rect.x, rect.y + rect.h * 0.5));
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

fn header_icon(
    ui: &mut Ui<'_>,
    p: Palette,
    label: &str,
    glyph: Glyph,
    size: f32,
    pressed: Option<bool>,
) -> bool {
    let width = if pressed.is_some() { 26. } else { 24. };
    ui.key(label, |ui| {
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
            let bitmap = glyph.bitmap(ink);
            ui.canvas(width, 26.).decorative().paint(|paint| {
                paint.bitmap(
                    &bitmap,
                    cpui::Rect::new((width - size) * 0.5, (26. - size) * 0.5, size, size),
                );
            });
            response.clicked()
        })
    })
}

fn language_picker(
    ui: &mut Ui<'_>,
    p: Palette,
    label: &str,
    current: Option<&str>,
    state: &mut State,
) -> Option<&'static str> {
    let anchor = ui
        .button(label)
        .icon_end(IconName::ChevronDown)
        .ghost()
        .metrics(26., 6., 4., 12., 12.)
        .colors(p.bar, p.hover, p.active, p.code_language, p.ink)
        .aria_label("选择代码语言")
        .tooltip("选择代码语言")
        .response();
    if anchor.clicked() {
        state.query.clear();
        state.choice = 0;
    }
    ui.popover(&anchor)
        .w(210)
        .children(|ui| {
            let search = ui
                .text_input(&mut state.query)
                .aria_label("搜索语言")
                .placeholder("搜索语言…")
                .autofocus()
                .w_fill()
                .response();
            if search.changed() {
                state.choice = 0;
            }
            let q = state.query.trim().to_lowercase();
            let mut matches: Vec<_> = LANGUAGES
                .iter()
                .filter_map(|v| {
                    let rank = std::iter::once(v.id)
                        .chain(std::iter::once(v.label))
                        .chain(v.aliases.iter().copied())
                        .map(str::to_lowercase)
                        .filter(|s| s.contains(&q))
                        .map(|s| !s.starts_with(&q))
                        .min()?;
                    Some((rank, v))
                })
                .collect();
            matches.sort_by_key(|&(rank, _)| rank);
            if matches.is_empty() {
                ui.text("未找到匹配语言").muted();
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
            let mut selected = (search.submitted()
                || (!anchor.clicked() && ui.key_pressed(Key::Enter)))
            .then(|| matches[state.choice % matches.len()].1.id);
            let mut scroll = ui
                .scroll()
                .w_fill()
                .h((matches.len() as f32 * 27.).min(240.));
            if down || up {
                scroll = scroll.scroll_to_offset((state.choice as f32 * 27. - 142.).max(0.));
            }
            scroll.children(|ui| {
                for (index, (_, v)) in matches.into_iter().enumerate() {
                    let item = ui
                        .button(v.label)
                        .ghost()
                        .w_fill()
                        .metrics(27., 8., 4., 12., 13.);
                    let item = if state.choice == index {
                        item.colors(p.selected, p.hover, p.active, p.ink, p.ink)
                    } else {
                        item
                    };
                    let item = if current == Some(v.id) {
                        item.icon_end(IconName::Check)
                    } else {
                        item
                    };
                    if item.clicked() {
                        selected = Some(v.id);
                    }
                }
            });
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
