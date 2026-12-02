use std::{
    ops::Range,
    sync::{
        LazyLock,
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

use cpui::Ui;
use noteboard_document::{Document, SemanticAnchor};
use regex::Regex;
use ropey::Rope;
use serde_json::Value;

use crate::{format::FileKind, session::View, tab::Tab};

const IDLE: Duration = Duration::from_millis(180);
const DESCRIPTION: &str = "字符含标点，省略空白。中日韩文字逐字计词，其余按连续字母或数字计词。笔记统计可见正文、代码、题注和容器标题。";

pub(super) fn is_code(tab: &Tab) -> bool {
    let language = tab
        .ready()
        .map_or(tab.format.language, |loaded| loaded.source.language());
    tab.format.is_code(language)
}

pub(super) fn show(ui: &mut Ui<'_>, values: (Option<Count>, Option<Count>), compact: bool) {
    if compact && let Some(selection) = values.1 {
        let description = values.0.map_or_else(
            || "当前选区".to_owned(),
            |total| format!("全文 {}", total.label()),
        );
        ui.text(format!("选中 {}", selection.label()))
            .text_size(12)
            .muted()
            .tooltip(description);
        return;
    }
    if let Some(total) = values.0 {
        ui.text(total.label())
            .text_size(12)
            .muted()
            .tooltip(DESCRIPTION);
    }
    if let Some(selection) = values.1 {
        ui.text(format!("选中 {}", selection.label()))
            .text_size(12)
            .muted()
            .tooltip("当前选区");
    }
}

pub(super) fn update(ui: &mut Ui<'_>, tab: &mut Tab) -> (Option<Count>, Option<Count>) {
    let semantic = tab.format.kind.note().is_some();
    if !semantic && (tab.format.kind != FileKind::Source || is_code(tab)) {
        return (None, None);
    }
    let view = tab.view;
    let Some(loaded) = tab.ready_mut() else {
        return (None, None);
    };
    let selection = if view == View::Note {
        loaded.note.as_ref().and_then(|note| {
            note.view
                .statistics_selection()
                .map(|(from, to)| Selection::Visual(from.clone(), to.clone()))
        })
    } else {
        let range = loaded.source.selection();
        (!range.is_empty()).then_some(Selection::Source(range))
    };
    let count_total = !loaded.awaiting_markdown();
    loaded.statistics.update(
        ui,
        Revision {
            source: loaded.source.revision(),
            semantic,
        },
        selection,
        loaded.source.text_rope(),
        count_total,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Revision {
    source: u64,
    semantic: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum Selection {
    Source(Range<usize>),
    Visual(SemanticAnchor, SemanticAnchor),
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    revision: Revision,
    selection: Option<Selection>,
}

impl Request {
    fn selection_index(&self) -> usize {
        usize::from(matches!(self.selection, Some(Selection::Visual(_, _))))
    }
}

struct ResultCounts {
    total: Option<Count>,
    selection: Option<Count>,
}

#[derive(Default)]
pub(crate) struct Cache {
    observed: Option<(Request, bool)>,
    due: Option<Instant>,
    wake_at: Option<Instant>,
    pending: Option<(Request, Receiver<ResultCounts>)>,
    total: Option<(Revision, Count)>,
    selections: [Option<(Request, Count)>; 2],
}

impl Cache {
    fn update(
        &mut self,
        ui: &mut Ui<'_>,
        revision: Revision,
        selection: Option<Selection>,
        text: &Rope,
        count_total: bool,
    ) -> (Option<Count>, Option<Count>) {
        let request = Request {
            revision,
            selection,
        };
        if let Some((active, result)) = &self.pending {
            match result.try_recv() {
                Ok(result) => {
                    if active.revision == request.revision
                        && let Some(total) = result.total
                    {
                        self.total = Some((revision, total));
                    }
                    if active == &request
                        && let Some(selection) = result.selection
                    {
                        self.selections[active.selection_index()] =
                            Some((active.clone(), selection));
                    }
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let total = self
            .total
            .filter(|(key, _)| *key == revision)
            .map(|(_, count)| count);
        let selection = self.selections[request.selection_index()]
            .as_ref()
            .filter(|(key, _)| key == &request)
            .map(|(_, count)| *count);
        let count_total = count_total && total.is_none();
        if !count_total && (selection.is_some() || request.selection.is_none()) {
            self.observed = None;
            return (total, selection);
        }
        let now = Instant::now();
        let observed = (request.clone(), count_total);
        if self.observed.as_ref() != Some(&observed) {
            self.observed = Some(observed);
            self.due = Some(now + IDLE);
        }
        if self.wake_at.is_some_and(|wake| wake <= now) {
            self.wake_at = None;
        }
        let due = self.due.filter(|_| self.pending.is_none());
        if let Some(due) = due {
            if due <= now {
                self.due = None;
                let snapshot = text.clone();
                let (output, result) = channel();
                let waker = ui.waker();
                let requested = request.clone();
                if std::thread::Builder::new()
                    .name("noteboard-text-stats".into())
                    .spawn(move || {
                        let counts = count_snapshot(&snapshot, requested, count_total);
                        if output.send(counts).is_ok() {
                            waker.wake();
                        }
                    })
                    .is_ok()
                {
                    self.pending = Some((request, result));
                }
            } else if self.wake_at.is_none_or(|wake| wake > due) {
                let waker = ui.waker();
                if std::thread::Builder::new()
                    .name("noteboard-text-stats-timer".into())
                    .spawn(move || {
                        std::thread::sleep(due.saturating_duration_since(Instant::now()));
                        waker.wake();
                    })
                    .is_ok()
                {
                    self.wake_at = Some(due);
                }
            }
        }
        (total, selection)
    }
}

fn count_snapshot(text: &Rope, request: Request, total: bool) -> ResultCounts {
    // NB's live source is its lossless authored Markdown projection.
    let document = (request.revision.semantic && total
        || matches!(request.selection, Some(Selection::Visual(_, _))))
    .then(|| Document::from_markdown_source(text.to_string()));
    let total = total.then(|| {
        document.as_ref().map_or_else(
            || count(text.chars()),
            |document| {
                let mut tally = Counter::default();
                for block in document.block_slice() {
                    if let Some(node) = &block.node {
                        tally.body(node);
                    }
                }
                tally.count
            },
        )
    });
    let selection = match request.selection {
        Some(Selection::Source(range)) => Some(count(text.byte_slice(range).chars())),
        Some(Selection::Visual(from, to)) => document
            .and_then(|document| document.rich_selection_text(&from, &to).ok())
            .map(|selected| count(selected.chars())),
        None => None,
    };
    ResultCounts { total, selection }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Count {
    characters: usize,
    words: usize,
}

impl Count {
    fn label(self) -> String {
        format!(
            "{} 字符 · {} 字词",
            grouped(self.characters),
            grouped(self.words)
        )
    }
}

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(char::from(digit));
    }
    output
}

#[derive(Default)]
struct Counter {
    count: Count,
    in_word: bool,
}

fn count(characters: impl Iterator<Item = char>) -> Count {
    let mut counter = Counter::default();
    counter.add(characters);
    counter.count
}

impl Counter {
    fn add(&mut self, characters: impl Iterator<Item = char>) {
        static CJK: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]").expect("Unicode scripts")
        });
        static WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[\p{L}\p{N}\p{M}]").expect("Unicode categories"));
        for character in characters {
            // Match the stable JavaScript implementation's ECMAScript whitespace.
            let whitespace =
                character.is_whitespace() && character != '\u{85}' || character == '\u{feff}';
            self.count.characters += usize::from(!whitespace);
            let mut bytes = [0; 4];
            let encoded = character.encode_utf8(&mut bytes);
            let cjk = !character.is_ascii() && CJK.is_match(encoded);
            let word = if character.is_ascii() {
                character.is_ascii_alphanumeric()
            } else {
                WORD.is_match(encoded)
            };
            if cjk {
                self.count.words += 1;
                self.in_word = false;
            } else if word {
                self.count.words += usize::from(!self.in_word);
                self.in_word = true;
            } else if !matches!(character, '\'' | '’') {
                self.in_word = false;
            }
        }
    }

    fn body(&mut self, node: &Value) {
        let kind = kind(node);
        self.in_word = false;
        if excluded(kind) {
            return;
        }
        if matches!(kind, "table" | "image") {
            let attrs = &node["attrs"];
            if let Some(caption) = attrs["captionContent"].as_array() {
                for part in caption {
                    self.inline(part);
                }
            } else if let Some(caption) = attrs["caption"].as_str() {
                self.add(caption.chars());
            }
        }
        match kind {
            "image" => {}
            "paragraph" | "heading" | "codeBlock" | "figureCaption" | "text" => self.inline(node),
            _ => {
                if matches!(kind, "githubAlert" | "disclosure")
                    && let Some(title) = node["attrs"]["title"].as_str()
                {
                    self.add(title.chars());
                }
                for child in children(node) {
                    self.body(child);
                }
            }
        }
    }

    fn inline(&mut self, node: &Value) {
        match kind(node) {
            kind if excluded(kind) || matches!(kind, "image" | "hardBreak") => {
                self.in_word = false;
            }
            "text" => self.add(node["text"].as_str().unwrap_or_default().chars()),
            _ => {
                for child in children(node) {
                    self.inline(child);
                }
            }
        }
    }
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or_default()
}

fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn excluded(kind: &str) -> bool {
    matches!(
        kind,
        "annotationStore"
            | "annotationBody"
            | "documentPresentation"
            | "nativeError"
            | "authoringRaw"
            | "mathInline"
            | "mathBlock"
            | "mermaidBlock"
            | "plantumlBlock"
            | "infographicBlock"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_visible_note_prose_including_marks_code_and_captions() {
        let image = noteboard_document::authored_block(&serde_json::json!({
            "type": "image", "attrs": {"src": "https://example.invalid/path", "caption": "caption 文"}
        }));
        let diagram = noteboard_document::authored_block(&serde_json::json!({
            "type": "mermaidBlock", "attrs": {"code": "GRAPH HIDDEN"}
        }));
        let text = Rope::from_str(&format!(
            "# Note\n\nSome **plain** 中文 & don't.\n\n$abc$ after\n\n```js\nconst a = 1;\n```\n\n{image}\n\n{diagram}"
        ));
        let request = Request {
            revision: Revision {
                source: 0,
                semantic: true,
            },
            selection: None,
        };
        let result = count_snapshot(&text, request, true);
        let expected =
            count("Note\nSome plain 中文 & don't.\nafter\nconst a = 1;\ncaption 文".chars());
        assert_eq!(result.total, Some(expected));
        assert_eq!(result.selection, None);
    }

    #[test]
    fn a_visual_selection_counts_the_displayed_words_across_marks() {
        let text = Rope::from_str("Ignore this.\n\nStart **plain** 中文 end.");
        let request = Request {
            revision: Revision {
                source: 0,
                semantic: true,
            },
            selection: Some(Selection::Visual(
                SemanticAnchor {
                    block_index: 1,
                    path: vec![1],
                    byte_in_value: 0,
                },
                SemanticAnchor {
                    block_index: 1,
                    path: vec![2],
                    byte_in_value: " 中文".len(),
                },
            )),
        };
        let result = count_snapshot(&text, request, false);
        assert_eq!(result.total, None);
        assert_eq!(
            result.selection,
            Some(Count {
                characters: 7,
                words: 3
            })
        );
    }

    #[test]
    fn reports_selected_unicode_text_without_counting_the_rest() {
        let body = "甲 can't 2.5 カ̈ 🐱";
        let text = Rope::from_str(&format!("skip {body} rest"));
        let request = Request {
            revision: Revision {
                source: 0,
                semantic: false,
            },
            selection: Some(Selection::Source(5..5 + body.len())),
        };
        let result = count_snapshot(&text, request, false);
        assert_eq!(result.total, None);
        assert_eq!(
            result.selection,
            Some(Count {
                characters: 12,
                words: 6
            })
        );
    }
}
