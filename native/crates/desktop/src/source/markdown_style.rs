use std::{borrow::Cow, ops::Range, sync::LazyLock};

use cpui::Input;
use noteboard_document::{BlockKind, Document, Format, RichFormat, SemanticAnchor, TextMark};
use regex::Regex;
use serde_json::Value;

use super::SourceEditor;
use crate::preferences::Bindings;
use crate::rich::toolbar::DEFAULT_HIGHLIGHT;

#[derive(Clone, Copy)]
pub(crate) enum Command {
    Wrap(&'static str),
    Underline,
    Highlight,
    Ink(Option<u32>),
    Paint(Option<u32>),
    Clear,
    Heading(u8),
    List(&'static str),
    Link,
    Image,
    Quote,
    Table(u8),
    Math(bool),
    Diagram(bool),
    Alert(&'static str),
    Date,
    CodeBlock,
    Rule,
}

const COMMANDS: &[(&str, Command)] = &[
    ("markdown.bold", Command::Wrap("**")),
    ("markdown.italic", Command::Wrap("*")),
    ("markdown.strike", Command::Wrap("~~")),
    ("markdown.underline", Command::Underline),
    ("markdown.highlight", Command::Highlight),
    ("markdown.clearStyles", Command::Clear),
    ("markdown.heading0", Command::Heading(0)),
    ("markdown.heading1", Command::Heading(1)),
    ("markdown.heading2", Command::Heading(2)),
    ("markdown.heading3", Command::Heading(3)),
    ("markdown.heading4", Command::Heading(4)),
    ("markdown.heading5", Command::Heading(5)),
    ("markdown.heading6", Command::Heading(6)),
    ("markdown.bulletList", Command::List("- ")),
    ("markdown.orderedList", Command::List("1. ")),
    ("markdown.taskList", Command::List("- [ ] ")),
    ("markdown.link", Command::Link),
    ("markdown.codeBlock", Command::CodeBlock),
    ("markdown.rule", Command::Rule),
];

static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,6}[\t ]+").unwrap());
static LIST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[-+*] (?:\[[ xX]\] )?|\d+[.)] )").unwrap());
static STRUCTURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^([\t ]*)(?:#{1,6}[\t ]+|(?:>[\t ]*)+|[-+*][\t ]+(?:\[[ xX]\][\t ]+)?|\d+[.)][\t ]+)",
    )
    .unwrap()
});

pub(super) fn shortcut(bindings: &Bindings, input: &Input) -> Option<Command> {
    COMMANDS
        .iter()
        .find_map(|(id, command)| bindings.matches(input, id).then_some(*command))
}

impl SourceEditor {
    pub(crate) fn apply_markdown_style(&mut self, command: Command) {
        if self.read_only {
            return;
        }
        let selection = self.buffer.selection();
        let range = selection.range();
        match command {
            Command::Wrap(marker) => self.markdown_wrap(range, marker),
            Command::Heading(0) => self.markdown_paragraph(),
            Command::Heading(level) => {
                let line = self.buffer.line(range.start);
                let from = self.buffer.line_start(line);
                let text = self
                    .buffer
                    .rope()
                    .byte_slice(from..self.buffer.line_end(line));
                let remove = HEADING
                    .find(&Cow::from(text))
                    .map_or(0, |prefix| prefix.end());
                self.buffer.replace_prefixes(vec![(
                    from,
                    remove,
                    format!("{} ", "#".repeat(level as usize)),
                )]);
            }
            Command::List(marker) => self.markdown_lists(range, marker),
            Command::Link | Command::Image => {
                let label = self.buffer.selected_text();
                let label = if range.is_empty() {
                    Cow::Borrowed(if matches!(command, Command::Image) {
                        "图片"
                    } else {
                        "链接文字"
                    })
                } else {
                    Cow::from(label)
                };
                let image = if matches!(command, Command::Image) {
                    "!"
                } else {
                    ""
                };
                let url_start = range.start + label.len() + image.len() + 3;
                let text = format!("{image}[{label}](https://)");
                self.markdown_replace(range, &text, url_start..url_start + "https://".len());
            }
            Command::Quote => {
                let line = self.buffer.line(range.start);
                self.buffer
                    .replace_prefixes(vec![(self.buffer.line_start(line), 0, "> ".into())]);
            }
            Command::Table(size) => {
                let newline = self.line_ending().separator();
                let row = |cells: Vec<String>| format!("| {} |{newline}", cells.join(" | "));
                let header = row((1..=size).map(|column| format!("列 {column}")).collect());
                let divider = row(vec!["---".into(); size as usize]);
                let blank = row(vec![String::new(); size as usize]).repeat(size as usize - 1);
                self.replace(
                    range.start..range.start,
                    &format!("{newline}{header}{divider}{blank}{newline}"),
                );
            }
            Command::Math(display) => {
                let newline = self.line_ending().separator();
                let (prefix, suffix) = if display {
                    (
                        format!("{newline}$${newline}"),
                        format!("{newline}$${newline}"),
                    )
                } else {
                    ("$".into(), "$".into())
                };
                let at = range.start + prefix.len();
                self.markdown_replace(
                    range.start..range.start,
                    &format!("{prefix}{suffix}"),
                    at..at,
                );
            }
            Command::Diagram(infographic) => {
                let newline = self.line_ending().separator();
                let (language, text) = if infographic {
                    (
                        "infographic",
                        "type: metrics\nitems:\n  - label: 指标\n    value: 0",
                    )
                } else {
                    ("mermaid", "flowchart LR\n  A --> B")
                };
                let fence = char::from(0x60).to_string().repeat(3);
                self.replace(
                    range.start..range.start,
                    &format!(
                        "{newline}{fence}{language}{newline}{}{newline}{fence}{newline}",
                        text.replace('\n', newline)
                    ),
                );
            }
            Command::Alert(kind) => {
                let newline = self.line_ending().separator();
                self.replace(
                    range.start..range.start,
                    &format!("{newline}> [!{kind}]{newline}> 提示内容{newline}{newline}"),
                );
            }
            Command::Date => {
                self.replace(range, &cpui::Date::today().to_string());
            }
            Command::Rule | Command::CodeBlock => {
                let newline = self.line_ending().separator();
                let before = format!("{newline}{newline}");
                let (text, caret) = if matches!(command, Command::Rule) {
                    let text = format!("{before}---{before}");
                    let len = text.len();
                    (text, range.start + len)
                } else {
                    let delimiter = char::from(0x60).to_string().repeat(3);
                    let prefix = format!("{before}{delimiter}{newline}");
                    (
                        format!(
                            "{prefix}{}{newline}{delimiter}{before}",
                            self.buffer.selected_text()
                        ),
                        range.start + prefix.len(),
                    )
                };
                self.markdown_replace(range, &text, caret..caret);
            }
            Command::Underline
            | Command::Highlight
            | Command::Ink(_)
            | Command::Paint(_)
            | Command::Clear => {
                self.markdown_semantic_mark(command);
            }
        }
        self.reveal();
    }

    fn markdown_replace(&mut self, range: Range<usize>, text: &str, new: Range<usize>) {
        if self.replace(range, text) {
            self.buffer.select(new.start, new.end);
        }
    }

    fn markdown_wrap(&mut self, range: Range<usize>, marker: &str) {
        let width = marker.len();
        let rope = self.buffer.rope();
        let original = Cow::from(rope.byte_slice(range.clone()));
        let inside = original.len() >= 2 * width
            && original.starts_with(marker)
            && original.ends_with(marker);
        let surrounding = range.start >= width
            && range.end + width <= rope.len_bytes()
            && rope
                .get_byte_slice(range.start - width..range.start)
                .is_some_and(|slice| slice == marker)
            && rope
                .get_byte_slice(range.end..range.end + width)
                .is_some_and(|slice| slice == marker);
        let start = if surrounding {
            range.start - width
        } else {
            range.start
        };
        let end = if surrounding {
            range.end + width
        } else {
            range.end
        };
        let content = if inside {
            &original[width..original.len() - width]
        } else {
            &original
        };
        let from = start + if surrounding || inside { 0 } else { width };
        let to = from + content.len();
        let replacement = if surrounding || inside {
            content.to_owned()
        } else {
            format!("{marker}{content}{marker}")
        };
        self.markdown_replace(start..end, &replacement, from..to);
    }

    fn markdown_lists(&mut self, range: Range<usize>, marker: &str) {
        let edits = (self.buffer.line(range.start)..=self.buffer.line(range.end))
            .map(|line| {
                let from = self.buffer.line_start(line);
                let text = Cow::from(
                    self.buffer
                        .rope()
                        .byte_slice(from..self.buffer.line_end(line)),
                );
                let previous = LIST.find(&text).map_or("", |token| token.as_str());
                let prefix = if previous == marker { "" } else { marker };
                (from, previous.len(), prefix.to_owned())
            })
            .collect();
        self.buffer.replace_prefixes(edits);
    }

    fn markdown_paragraph(&mut self) {
        let document = Document::from_markdown_source(self.text());
        let edits = self
            .buffer
            .selected_lines()
            .filter_map(|line| {
                let from = self.buffer.line_start(line);
                let text = Cow::from(
                    self.buffer
                        .rope()
                        .byte_slice(from..self.buffer.line_end(line)),
                );
                let prefix = STRUCTURE.captures(&text)?;
                let start = from + prefix.get(1)?.end();
                let end = from + prefix.get(0)?.end();
                if document.block_at(end).is_some_and(|block| {
                    matches!(
                        block.kind,
                        BlockKind::Code(_) | BlockKind::Math | BlockKind::Diagram(_)
                    )
                }) {
                    return None;
                }
                Some((start, end - start, String::new()))
            })
            .collect();
        self.buffer.replace_prefixes(edits);
    }

    fn markdown_semantic_mark(&mut self, command: Command) {
        let current = self.buffer.selection();
        let mut selection = current.range();
        let caret = selection.is_empty();
        let before = self.text();
        let mut document = Document::open(Format::Markdown, &before);
        let clear = matches!(command, Command::Clear);
        if clear && caret {
            let line = self.buffer.line(current.head);
            selection = self.buffer.line_start(line)..self.buffer.line_end(line);
        }
        let Some((mut from, mut to)) = endpoints(&document, selection, clear) else {
            return;
        };
        if from == to {
            let Some(node) = leaf(&document, &from) else {
                return;
            };
            let mark = match command {
                Command::Underline => "underline",
                Command::Ink(_) => "textColor",
                _ => "highlight",
            };
            if clear || !has_mark(node, mark) {
                return;
            }
            from.byte_in_value = 0;
            to.byte_in_value = node["text"].as_str().unwrap_or_default().len();
        }
        let format = match command {
            Command::Underline => RichFormat::Mark(TextMark::Underline),
            Command::Highlight => RichFormat::Highlight(
                (!all_marked(&document, &from, &to, "highlight")).then_some(DEFAULT_HIGHLIGHT),
            ),
            Command::Clear => RichFormat::ClearText,
            Command::Ink(value) => RichFormat::TextColor(value),
            Command::Paint(value) => RichFormat::Highlight(value),
            _ => return,
        };
        let (from, to) = if current.anchor <= current.head {
            (from, to)
        } else {
            (to, from)
        };
        let Ok((anchor, head)) = document.format_source_selection(&from, &to, format) else {
            return;
        };
        let after = document.source();
        if after == before {
            return;
        }
        let a = document.source_byte_at(&anchor);
        let h = document.source_byte_at(&head);
        let (range, new) = minimal_change(&self.buffer, &before, after);
        let old_start = range.start;
        let old_end = range.end;
        if self.replace(range, &after[new.clone()]) {
            let (a, h) = if caret {
                let at = if current.head <= old_start {
                    current.head
                } else if current.head >= old_end {
                    current.head - old_end + new.end
                } else {
                    h.unwrap_or(old_start)
                };
                (at, at)
            } else {
                (a.unwrap_or(new.start), h.unwrap_or(new.end))
            };
            self.buffer.select(a, h);
        }
    }
}

fn endpoints(
    document: &Document,
    range: Range<usize>,
    clear: bool,
) -> Option<(SemanticAnchor, SemanticAnchor)> {
    let endpoint = |byte, right| {
        let blocks = document.block_slice();
        let index = blocks.partition_point(|block| {
            if right {
                block.range.start < byte
            } else {
                block.range.end <= byte
            }
        });
        let index = if right {
            index.saturating_sub(1)
        } else {
            index.min(blocks.len().checked_sub(1)?)
        };
        let block = blocks.get(index)?;
        let (path, byte_in_value) = block.semantic_anchor_at(byte)?;
        let anchor = SemanticAnchor {
            block_index: index,
            path,
            byte_in_value,
        };
        let node = leaf(document, &anchor)?;
        let exact = block.source_byte_at(&anchor.path, anchor.byte_in_value) == Some(byte);
        let boundary = byte == block.range.start || byte == block.range.end;
        ((exact || boundary) && (clear || !has_mark(node, "code"))).then_some(anchor)
    };
    Some((endpoint(range.start, false)?, endpoint(range.end, true)?))
}

fn leaf<'a>(document: &'a Document, anchor: &SemanticAnchor) -> Option<&'a Value> {
    let mut node = document
        .block_slice()
        .get(anchor.block_index)?
        .node
        .as_ref()?;
    for &index in &anchor.path {
        if matches!(node["type"].as_str(), Some("codeBlock" | "authoringRaw")) {
            return None;
        }
        node = node["content"].as_array()?.get(index)?;
    }
    (node["type"].as_str() == Some("text")).then_some(node)
}

fn has_mark(node: &Value, name: &str) -> bool {
    node["marks"]
        .as_array()
        .is_some_and(|marks| marks.iter().any(|mark| mark["type"].as_str() == Some(name)))
}

fn all_marked(
    document: &Document,
    left: &SemanticAnchor,
    right: &SemanticAnchor,
    name: &str,
) -> bool {
    fn check(
        node: &Value,
        path: &mut Vec<usize>,
        start: Option<&SemanticAnchor>,
        end: Option<&SemanticAnchor>,
        name: &str,
    ) -> bool {
        if let Some(text) = node["text"].as_str() {
            let inside = start.is_none_or(|start| {
                path.as_slice() > start.path.as_slice()
                    || (path == &start.path && start.byte_in_value < text.len())
            }) && end.is_none_or(|end| {
                path.as_slice() < end.path.as_slice()
                    || (path == &end.path && end.byte_in_value > 0)
            });
            return !inside || has_mark(node, "code") || has_mark(node, name);
        }
        node["content"].as_array().is_none_or(|children| {
            children.iter().enumerate().all(|(index, child)| {
                path.push(index);
                let matches = check(child, path, start, end, name);
                path.pop();
                matches
            })
        })
    }
    (left.block_index..=right.block_index).all(|index| {
        document.block_slice()[index]
            .node
            .as_ref()
            .is_none_or(|node| {
                check(
                    node,
                    &mut Vec::new(),
                    (index == left.block_index).then_some(left),
                    (index == right.block_index).then_some(right),
                    name,
                )
            })
    })
}

fn minimal_change(
    buffer: &super::Buffer,
    before: &str,
    after: &str,
) -> (Range<usize>, Range<usize>) {
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let from = buffer.clamp_boundary(prefix);
    let suffix = before.as_bytes()[from..]
        .iter()
        .rev()
        .zip(after.as_bytes()[from..].iter().rev())
        .take(before.len().min(after.len()) - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    let original_end = before.len() - suffix;
    let clamped = buffer.clamp_boundary(original_end);
    let end = if clamped == original_end {
        clamped
    } else {
        buffer.offset_char(clamped, true)
    };
    let new_end = after.len() - suffix + end - original_end;
    (from..end, from..new_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen, Shortcut, Theme, Ui};

    struct Pane {
        editor: SourceEditor,
        focus: bool,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.editor.show(
                ui,
                ThemeName::ChenGuang.palette(),
                650.0,
                400.0,
                std::mem::take(&mut self.focus),
            );
        }
    }

    fn fixture(text: &str) -> (Pane, Context, Offscreen) {
        let mut source = SourceEditor::new(text);
        source.set_language("md");
        source.set_shortcuts(&Bindings::default(), false);
        source.set_markdown_shortcuts(true);
        let mut pane = Pane {
            editor: source,
            focus: true,
        };
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(650.0, 400.0, 1.0).unwrap();
        context.frame(&mut target, &mut pane);
        (pane, context, target)
    }

    fn send(pane: &mut Pane, ctx: &mut Context, target: &mut Offscreen, shortcut: Shortcut) {
        ctx.input.shortcuts.push(shortcut);
        ctx.frame(target, pane);
    }

    #[test]
    fn markdown_source_uses_legacy_aliases_link_selection_and_one_step_undo() {
        let (mut pane, mut ctx, mut target) = fixture("中文\r\n正文");
        let end = "中文".len();
        pane.editor.select_range(0..end);
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('b'));
        assert_eq!(pane.editor.text(), "**中文**\r\n正文");
        assert_eq!(pane.editor.selection(), 2..2 + end);
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('b'));
        assert_eq!(pane.editor.text(), "中文\r\n正文");
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), "**中文**\r\n正文");
        assert_eq!(pane.editor.selection(), 2..2 + end);
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.selection(), 0..end);

        send(
            &mut pane,
            &mut ctx,
            &mut target,
            Shortcut::command('1').alt(),
        );
        assert!(pane.editor.text().starts_with("# 中文"));
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('0'));
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('k'));
        assert_eq!(pane.editor.text(), "[中文](https://)\r\n正文");
        assert_eq!(&pane.editor.text()[pane.editor.selection()], "https://");
    }

    #[test]
    fn markdown_source_semantic_marks_keep_link_targets_and_fenced_content() {
        let contents = "中文 [链接](https://example.test/a)";
        let (mut pane, mut ctx, mut target) = fixture(contents);
        let text_end = "中文".len();
        pane.editor.select_range(0..text_end);
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('u'));
        assert_ne!(pane.editor.text(), contents);
        assert!(pane.editor.text().contains("https://example.test/a"));
        assert_eq!(&pane.editor.text()[pane.editor.selection()], "中文");
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('u'));
        assert_eq!(pane.editor.text(), contents);

        send(
            &mut pane,
            &mut ctx,
            &mut target,
            Shortcut::command('h').shift(),
        );
        assert_eq!(pane.editor.text(), "==中文== [链接](https://example.test/a)");
        send(
            &mut pane,
            &mut ctx,
            &mut target,
            Shortcut::command('h').shift(),
        );
        assert_eq!(pane.editor.text(), contents);

        let at = contents.find("example").unwrap();
        pane.editor.select_range(at..at + "example".len());
        let revision = pane.editor.revision();
        send(&mut pane, &mut ctx, &mut target, Shortcut::command('u'));
        assert_eq!(pane.editor.revision(), revision);

        let mixed = "正文 `literal` 后文";
        let (mut mixed_pane, mut mixed_ctx, mut mixed_target) = fixture(mixed);
        mixed_pane.editor.select_range(0..mixed.len());
        send(
            &mut mixed_pane,
            &mut mixed_ctx,
            &mut mixed_target,
            Shortcut::command('u'),
        );
        let marked = mixed_pane.editor.text();
        assert_ne!(marked, mixed);
        assert!(marked.contains("`literal`"), "{marked}");
        send(
            &mut mixed_pane,
            &mut mixed_ctx,
            &mut mixed_target,
            Shortcut::command('u'),
        );
        assert_eq!(mixed_pane.editor.text(), mixed);

        let title = "## **标记**\r\n\r\n~~~md\r\n- 保留\r\n~~~";
        let (mut notes, mut ctx, mut target) = fixture(title);
        notes.editor.select_range(0..title.len());
        send(&mut notes, &mut ctx, &mut target, Shortcut::command('0'));
        assert_eq!(
            notes.editor.text(),
            "**标记**\r\n\r\n~~~md\r\n- 保留\r\n~~~"
        );
        let end = "**标记**".len();
        notes.editor.select_range(0..end);
        send(
            &mut notes,
            &mut ctx,
            &mut target,
            Shortcut::command(char::from(92)),
        );
        assert_eq!(notes.editor.text(), "标记\r\n\r\n~~~md\r\n- 保留\r\n~~~");
        assert!(notes.editor.undo());
        assert!(notes.editor.text().starts_with("**标记**"));
    }

    #[test]
    fn noteboard_source_shortcut_persists_the_default_highlight() {
        let mut note = Document::empty(Format::NoteBoard);
        note.sync_source("中文").unwrap();
        let (mut pane, mut ctx, mut target) = fixture(note.source());
        pane.editor.set_language("noteboard");
        pane.editor.select_range(0.."中文".len());
        send(
            &mut pane,
            &mut ctx,
            &mut target,
            Shortcut::command('h').shift(),
        );
        assert_eq!(pane.editor.text(), "==中文==");
        note.sync_source(&pane.editor.text()).unwrap();
        let reopened = Document::open(Format::NoteBoard, &note.serialize());
        let mark = &reopened.block_slice()[0].node.as_ref().unwrap()["content"][0]["marks"][0];
        assert_eq!(mark["type"], "highlight");
        assert_eq!(mark["attrs"]["color"], "#fef08a");
    }
}
