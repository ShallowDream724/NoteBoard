use cpui::{Input, Painter};

use crate::preferences::Bindings;

use super::{SourceEditor, structure};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Markdown(super::markdown_style::Command),
    Fold,
    Unfold,
    BlankLine,
    MoveLine(bool),
    CopyLine(bool),
    Cursor(bool),
    SelectLine,
    DeleteLine,
    Indent(bool),
    AutoIndent,
    MatchBracket,
    FoldAll(bool),
    SelectionHistory(bool),
    SelectParent,
    TabFocus,
    Comment,
    JumpWord { forwards: bool, select: bool },
}

const ACTIONS: &[(&str, Action)] = &[
    ("code.fold", Action::Fold),
    ("code.unfold", Action::Unfold),
    ("code.blankLine", Action::BlankLine),
    ("code.moveLineUp", Action::MoveLine(true)),
    ("code.moveLineDown", Action::MoveLine(false)),
    ("code.copyLineUp", Action::CopyLine(true)),
    ("code.copyLineDown", Action::CopyLine(false)),
    ("code.cursorAbove", Action::Cursor(true)),
    ("code.cursorBelow", Action::Cursor(false)),
    ("code.selectLine", Action::SelectLine),
    ("code.deleteLine", Action::DeleteLine),
    ("code.indentLess", Action::Indent(true)),
    ("code.indentMore", Action::Indent(false)),
    ("code.indentSelection", Action::AutoIndent),
    ("code.matchingBracket", Action::MatchBracket),
    ("code.foldAll", Action::FoldAll(true)),
    ("code.unfoldAll", Action::FoldAll(false)),
    ("code.undoSelection", Action::SelectionHistory(false)),
    ("code.redoSelection", Action::SelectionHistory(true)),
    ("code.selectParent", Action::SelectParent),
    ("code.tabFocus", Action::TabFocus),
    ("code.comment", Action::Comment),
    (
        "code.syntaxLeft",
        Action::JumpWord {
            forwards: false,
            select: false,
        },
    ),
    (
        "code.syntaxRight",
        Action::JumpWord {
            forwards: true,
            select: false,
        },
    ),
    (
        "code.selectSyntaxLeft",
        Action::JumpWord {
            forwards: false,
            select: true,
        },
    ),
    (
        "code.selectSyntaxRight",
        Action::JumpWord {
            forwards: true,
            select: true,
        },
    ),
];

pub(crate) fn supports(id: &str) -> bool {
    ACTIONS.iter().any(|(command, _)| *command == id)
}

pub(super) fn shortcut(bindings: &Bindings, input: &Input, code_context: bool) -> Option<Action> {
    ACTIONS.iter().find_map(|(id, action)| {
        let code_only = matches!(
            action,
            Action::SelectParent | Action::SelectionHistory(false) | Action::Comment
        );
        ((code_context || !code_only) && bindings.matches(input, id)).then_some(*action)
    })
}

impl SourceEditor {
    pub(super) fn authoring_action(&mut self, p: &Painter<'_>, action: Action) {
        let line = self.buffer.line(self.caret());
        match action {
            Action::Fold | Action::Unfold => {
                self.toggle_fold(
                    line,
                    matches!(action, Action::Fold),
                    matches!(action, Action::Unfold),
                );
            }
            Action::Cursor(above) => self.add_cursor(p, above),
            Action::SelectLine => self.buffer.select_lines(),
            Action::FoldAll(enabled) => {
                let folds = if enabled {
                    structure::all_folds(&self.buffer, &self.syntax)
                } else {
                    vec![]
                };
                if let Some(hidden) = folds.iter().find(|range| range.contains(&line)) {
                    self.buffer
                        .move_to(self.buffer.line_end(hidden.start - 1), false);
                }
                self.display.replace_folds(folds);
            }
            Action::SelectionHistory(redo) => {
                self.buffer.replay_selection(redo);
            }
            Action::SelectParent => {
                let selection = self.selection();
                if selection.is_empty() {
                    let word = self.buffer.word_at(self.caret());
                    if !word.is_empty() {
                        self.buffer.select(word.start, word.end);
                    }
                } else if let Some(range) = structure::enclosing_range(&self.buffer, selection) {
                    self.buffer.select(range.start, range.end);
                }
            }
            Action::TabFocus => self.view.tab_navigation = !self.view.tab_navigation,
            Action::MatchBracket => {
                if let Some(pair) = structure::match_at(&self.buffer, &self.syntax)
                    && let Some(partner) = pair.partner
                {
                    self.buffer.move_to(partner.start, false);
                }
            }
            Action::JumpWord { forwards, select } => {
                let at = self.buffer.offset_word(self.caret(), forwards);
                self.buffer.move_to(at, select);
            }
            _ if self.read_only => return,
            Action::Markdown(command) => self.apply_markdown_style(command),
            Action::BlankLine => {
                let start = self.buffer.line_start(line);
                let position = self.buffer.line_end(line);
                let indent: String = self
                    .buffer
                    .rope()
                    .byte_slice(start..position)
                    .chars()
                    .take_while(|c| matches!(c, ' ' | '\t'))
                    .collect();
                let text = format!("{}{indent}", self.line_ending().separator());
                self.replace(position..position, &text);
            }
            Action::MoveLine(up) => {
                self.buffer.move_lines(up);
            }
            Action::CopyLine(up) => {
                self.buffer.copy_lines(up);
            }
            Action::DeleteLine => {
                self.buffer.delete_lines();
            }
            Action::Comment => {
                let prefix = match self.language() {
                    "py" | "python" | "rb" | "ruby" | "sh" | "bash" | "ps1" | "powershell"
                    | "yml" | "yaml" | "toml" | "dockerfile" | "makefile" => "#",
                    "sql" | "lua" => "--",
                    "ini" => ";",
                    "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" | "rs" | "rust"
                    | "go" | "java" | "kotlin" | "kt" | "cs" | "swift" | "c" | "cpp" | "h"
                    | "hpp" | "jsonc" | "php" | "dart" => "//",
                    _ => return,
                };
                self.buffer.toggle_comments(prefix);
            }
            Action::Indent(reverse) => {
                if self.buffer.has_extra_selections() {
                    self.buffer.indent_at_selections(reverse);
                } else {
                    self.buffer.indent(reverse);
                }
            }
            Action::AutoIndent => {
                super::indentation::auto_indent(&mut self.buffer, &self.language);
            }
        }
        if !matches!(action, Action::Cursor(_)) {
            self.view.preferred_x = None;
        }
        self.reveal();
        self.invalidate_lines();
    }

    fn add_cursor(&mut self, p: &Painter<'_>, above: bool) {
        let edge = self
            .buffer
            .extra_selections()
            .iter()
            .fold(self.caret(), |edge, selection| {
                if above {
                    edge.min(selection.head)
                } else {
                    edge.max(selection.head)
                }
            });
        let line = self.buffer.line(edge);
        let target = if above {
            line.checked_sub(1)
        } else {
            Some(line + 1)
        };
        let Some(target) = target.filter(|line| *line < self.buffer.line_count()) else {
            return;
        };
        self.ensure_line(p, line);
        self.ensure_line(p, target);
        let offset = edge - self.buffer.line_start(line);
        let x = self
            .view
            .preferred_x
            .unwrap_or_else(|| self.lines.get(&self.buffer, line, p).x(offset));
        self.view.preferred_x = Some(x);
        let target_line = self.lines.get(&self.buffer, target, p);
        let byte = target_line.byte_in_part(0, x);
        self.buffer
            .add_cursor(self.buffer.line_start(target) + byte);
    }
}
