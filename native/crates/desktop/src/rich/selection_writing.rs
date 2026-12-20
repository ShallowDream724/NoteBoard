use noteboard_document::{Document, SemanticAnchor};

const PAIRS: &[Pair] = &[
    Pair {
        left: "==",
        right: "==",
    },
    Pair {
        left: "**",
        right: "**",
    },
    Pair {
        left: "__",
        right: "__",
    },
    Pair {
        left: "~~",
        right: "~~",
    },
    Pair {
        left: "`",
        right: "`",
    },
    Pair {
        left: "$",
        right: "$",
    },
    Pair {
        left: "￥",
        right: "￥",
    },
    Pair {
        left: "¥",
        right: "¥",
    },
    Pair {
        left: "(",
        right: ")",
    },
    Pair {
        left: "[",
        right: "]",
    },
    Pair {
        left: "{",
        right: "}",
    },
    Pair {
        left: "（",
        right: "）",
    },
    Pair {
        left: "【",
        right: "】",
    },
    Pair {
        left: "「",
        right: "」",
    },
    Pair {
        left: "《",
        right: "》",
    },
    Pair {
        left: "“",
        right: "”",
    },
    Pair {
        left: "‘",
        right: "’",
    },
];

#[derive(Clone, Copy)]
struct Pair {
    left: &'static str,
    right: &'static str,
}

pub(super) struct ActivePair {
    pub(super) start: SemanticAnchor,
    pub(super) end: SemanticAnchor,
    pub(super) right: &'static str,
    pub(super) symmetric: bool,
}

#[derive(Default)]
pub(in crate::rich) struct Session {
    typed: Option<(u64, SemanticAnchor, Option<ActivePair>)>,
    after_inline: Option<(u64, SemanticAnchor)>,
    pub(in crate::rich) code_focus: Option<SemanticAnchor>,
}

impl Session {
    pub(in crate::rich) fn clear(&mut self) {
        self.typed = None;
        self.after_inline = None;
    }

    pub(super) fn continues(&self, document: &Document, at: &SemanticAnchor) -> bool {
        self.typed
            .as_ref()
            .is_some_and(|(revision, caret, _)| *revision == document.revision() && caret == at)
    }

    pub(super) fn pair(&self, document: &Document, at: &SemanticAnchor) -> Option<&ActivePair> {
        self.continues(document, at)
            .then(|| self.typed.as_ref()?.2.as_ref())
            .flatten()
    }

    pub(super) fn plain_after_inline(&self, document: &Document, at: &SemanticAnchor) -> bool {
        self.after_inline
            .as_ref()
            .is_some_and(|(revision, caret)| *revision == document.revision() && caret == at)
    }

    pub(in crate::rich) fn leave_inline(&mut self, document: &Document, caret: &SemanticAnchor) {
        self.clear();
        self.after_inline = Some((document.revision(), caret.clone()));
    }

    pub(in crate::rich) fn record(
        &mut self,
        document: &Document,
        mut caret: SemanticAnchor,
        text: &str,
        continuing: bool,
    ) -> SemanticAnchor {
        let paired = document.writing_text(&caret, 16, 0).and_then(|run| {
            let pair = new_pair(&run.text, text, continuing)?;
            let middle = run.cursor - pair.right.len();
            Some((
                run.anchor(middle),
                ActivePair {
                    start: run.anchor(middle - pair.left.len()),
                    end: caret.clone(),
                    right: pair.right,
                    symmetric: pair.left == pair.right,
                },
            ))
        });
        let pair = paired.map(|(middle, pair)| {
            caret = middle;
            pair
        });
        self.typed = Some((document.revision(), caret.clone(), pair));
        self.after_inline = None;
        caret
    }
}

fn new_pair(before: &str, typed: &str, continuing: bool) -> Option<Pair> {
    PAIRS.iter().copied().find(|pair| {
        let Some(prefix) = before
            .strip_suffix(pair.right)
            .and_then(|p| p.strip_suffix(pair.left))
        else {
            return false;
        };
        if !(continuing && (typed.ends_with(pair.right) || pair.right.ends_with(typed))
            || typed
                .strip_suffix(pair.right)
                .is_some_and(|p| p.ends_with(pair.left)))
        {
            return false;
        }
        // An escaped delimiter remains literal. A longer run stays available
        // for the block grammar and is never split into a shorter pair.
        let slashes = prefix
            .bytes()
            .rev()
            .take_while(|&byte| byte == b'\\')
            .count();
        slashes % 2 == 0
            && (pair.left != pair.right || !prefix.ends_with(pair.left.chars().next().unwrap()))
    })
}
