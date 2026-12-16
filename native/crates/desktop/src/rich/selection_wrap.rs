//! Fit the same grapheme advances used for hit testing. A change of weight,
//! colour or link target is not a line break, so segment the paragraph once.
use super::*;
use std::collections::VecDeque;

const OBJECT: &str = "\u{fffc}";

fn as_text(node: &Value) -> &str {
    match kind(node) {
        "hardBreak" => "\n",
        "mathInline" => OBJECT,
        _ => node["text"].as_str().unwrap_or_default(),
    }
}

/// The common single-run paragraph needs no copy. An inline formula has a
/// single wrapping position even when its source is several hundred bytes.
pub(super) fn paragraph(nodes: &[Value]) -> Cow<'_, str> {
    if let [node] = nodes {
        Cow::Borrowed(as_text(node))
    } else {
        Cow::Owned(nodes.iter().map(as_text).collect())
    }
}

struct Piece<'a> {
    text: &'a str,
    child: usize,
    start: usize,
    end: usize,
    advance: f32,
    gap: f32,
}

/// Keep at most the unfinished visual line. Each grapheme is measured once,
/// then moved into the output once, including on very long unbroken strings.
pub(super) struct Rows<'a, I: Iterator<Item = usize>> {
    breaks: std::iter::Peekable<I>,
    paragraph: &'a str,
    standalone_end: Option<usize>,
    compact_end: bool,
    pub(super) prose_em: f32,
    byte: usize,
    limit: f32,
    width: f32,
    split: usize,
    pending: VecDeque<Piece<'a>>,
    lines: Vec<Line>,
}

pub(super) fn rows(limit: f32, paragraph: &str) -> Rows<'_, impl Iterator<Item = usize> + '_> {
    Rows {
        breaks: cpui::line_breaks(paragraph).peekable(),
        paragraph,
        standalone_end: None,
        compact_end: false,
        prose_em: f32::INFINITY,
        byte: 0,
        limit,
        width: 0.,
        split: 0,
        pending: VecDeque::new(),
        lines: Vec::new(),
    }
}

impl<'a, I: Iterator<Item = usize>> Rows<'a, I> {
    fn emit(&mut self, count: usize, wrapped: bool) {
        let mut line = Line {
            wrapped,
            ..Line::default()
        };
        for piece in self.pending.drain(..count) {
            if piece.start == piece.end {
                line.stops.push(Stop {
                    child: Some(piece.child),
                    byte: piece.start,
                    x: line.width,
                });
            } else {
                line.append(piece.child, piece.start, piece.end, piece.advance);
            }
            line.width += piece.gap;
        }
        self.width = if self.pending.is_empty() {
            0.
        } else {
            (self.width - line.width).max(0.)
        };
        self.split = 0;
        self.compact_end = false;
        self.lines.push(line);
    }

    pub(super) fn stop(&mut self, child: usize, byte: usize, gap: f32) {
        self.add("", child, byte, byte, 0., gap);
    }

    pub(super) fn newline(&mut self, child: usize, byte: usize, len: usize) {
        if self
            .pending
            .back()
            .is_none_or(|p| p.child != child || p.end != byte)
        {
            self.stop(child, byte, 0.);
        }
        self.emit(self.pending.len(), false);
        self.standalone_end = None;
        self.byte += len;
    }

    pub(super) fn formula(&mut self, child: usize, end: usize, advance: f32, gap: f32) {
        self.add(OBJECT, child, 0, end, advance, gap);
    }

    /// GB/T 15834 §5.1.10–11. Only use the empty trailing half of a
    /// left-aligned mark, never scale its ink or change a code column.
    fn fit_end_mark(&mut self, text: &str, advance: f32) -> f32 {
        if matches!(text, "，" | "。" | "、")
            && advance >= self.prose_em * 0.95
            && self.width + advance > self.limit
            && self.width + advance * 0.5 <= self.limit
            && self.breaks.peek() == Some(&self.byte)
        {
            self.compact_end = true;
            return advance * 0.5;
        }
        advance
    }

    pub(super) fn add(
        &mut self,
        text: &'a str,
        child: usize,
        start: usize,
        end: usize,
        mut advance: f32,
        gap: f32,
    ) {
        // A pair of Chinese ellipses occupies a line of its own (§5.1.5),
        // including when a style boundary falls between the marks.
        if !text.is_empty() {
            if self.compact_end {
                self.emit(self.pending.len(), true);
            }
            if self.standalone_end == Some(self.byte) {
                self.standalone_end = None;
                self.emit(self.pending.len(), false);
            }
            const DOUBLE: &str = "…………";
            if text == "…"
                && !self.paragraph[..self.byte].ends_with('…')
                && self.paragraph[self.byte..]
                    .strip_prefix(DOUBLE)
                    .is_some_and(|tail| !tail.starts_with('…'))
            {
                if self.width > 0. {
                    self.emit(self.pending.len(), false);
                }
                self.standalone_end = Some(self.byte + DOUBLE.len());
            }
        }
        while self.breaks.next_if(|&offset| offset <= self.byte).is_some() {
            if self.width > 0. {
                self.split = self.pending.len();
            }
        }
        self.byte += text.len();
        if gap == 0. && self.width + advance > self.limit {
            advance = self.fit_end_mark(text, advance);
        }
        // A trailing space at the right edge belongs to the preceding word.
        // Keep its byte stop even when its visual advance must be shortened.
        if text == " "
            && gap == 0.
            && self.width > 0.
            && self.pending.back().is_some_and(|p| p.text != " ")
        {
            advance = advance.min((self.limit - self.width).max(0.));
        }
        while self.width > 0. && self.width + advance + gap > self.limit {
            let count = if self.standalone_end == Some(self.byte)
                && self
                    .pending
                    .iter()
                    .rev()
                    .take(3)
                    .filter(|p| p.text == "…")
                    .count()
                    == 3
            {
                // In a three-cell column, keep both two-cell ellipses intact.
                self.pending.len() - 1
            } else if self.split > 0 {
                self.split
            } else {
                // An unbreakable word is itself wider than the line. Keep its
                // last letter with punctuation when a smaller unit will fit.
                let len = self.pending.len();
                let mut pair_start = None;
                (1..=len)
                    .rev()
                    .take(32)
                    .find(|&i| {
                        let right = self.pending.get(i).map_or(text, |g| g.text);
                        let left = self.pending[i - 1].text;
                        if matches!(right, "—" | "…") && left != right {
                            pair_start.get_or_insert(i);
                        }
                        !left.is_empty() && cpui::allows_line_break(left, right)
                    })
                    .or(pair_start)
                    .unwrap_or(len)
            };
            self.emit(count, true);
        }
        self.width += advance + gap;
        self.pending.push_back(Piece {
            text,
            child,
            start,
            end,
            advance,
            gap,
        });
    }

    pub(super) fn finish(mut self) -> Vec<Line> {
        self.emit(self.pending.len(), false);
        let line = self.lines.last_mut().unwrap();
        if line.stops.is_empty() {
            line.stops.push(Stop {
                child: None,
                byte: 0,
                x: 0.,
            });
        }
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(runs: &[&str], cols: usize) -> Vec<String> {
        let source = runs.concat();
        let mut rows = rows(cols as f32, &source);
        for (child, run) in runs.iter().enumerate() {
            for (byte, g) in run.grapheme_indices(true) {
                if g == "\n" {
                    rows.newline(child, byte, 1);
                } else {
                    rows.add(g, child, byte, byte + g.len(), 1., 0.);
                }
            }
        }
        rows.finish()
            .iter()
            .map(|line| {
                assert!(line.width <= cols as f32);
                line.fragments
                    .iter()
                    .map(|f| &runs[f.child][f.start..f.end])
                    .collect()
            })
            .collect()
    }

    #[test]
    fn punctuation_travels_with_text_across_style_boundaries() {
        assert_eq!(lines(&["春风吹", "来", "。"], 4), ["春风吹", "来。"]);
        assert_eq!(
            lines(&["清晨，", "好吗", "？！"], 5),
            ["清晨，好", "吗？！"]
        );
        assert_eq!(
            lines(&["他在看", "《", "山海经》"], 4),
            ["他在看", "《山海", "经》"]
        );
        assert_eq!(lines(&["We say", " hello", "!"], 12), ["We say ", "hello!"]);
        assert_eq!(lines(&["山谷\n。"], 2), ["山谷", "。"]);
    }

    #[test]
    fn chinese_line_edges_obey_opening_closing_and_unbreakable_mark_rules() {
        for mark in "，。．、；：！？》〉”’）】〕〗」』］｝·—–～／/".chars()
        {
            let text = format!("甲乙丙{mark}丁");
            assert_eq!(lines(&[&text], 3)[0], "甲乙", "{text}");
        }
        for mark in "《〈“‘（【〔〖「『［｛／/".chars() {
            let text = format!("甲乙{mark}丙丁");
            let first = if matches!(mark, '／' | '/') {
                "甲"
            } else {
                "甲乙"
            };
            assert_eq!(lines(&[&text], 3)[0], first, "{text}");
        }
        assert_eq!(lines(&["甲乙丙—", "—丁"], 4), ["甲乙", "丙——丁"]);
        assert_eq!(lines(&["甲乙丙…", "…丁"], 4), ["甲乙", "丙……丁"]);
        assert_eq!(lines(&["甲…", "……", "…乙"], 9), ["甲", "…………", "乙"]);
        assert_eq!(lines(&["甲…………乙"], 3), ["甲", "……", "……", "乙"]);
        assert_eq!(lines(&["甲——乙"], 2), ["甲", "——", "乙"]);
        assert_eq!(lines(&["甲乙丙？”"], 4), ["甲乙", "丙？”"]);
    }

    #[test]
    fn a_half_cell_can_hold_the_end_mark_but_never_another_letter() {
        for mark in ['，', '。', '、'] {
            let text = format!("甲乙{mark}A");
            let mut rows = rows(2.75, &text);
            rows.prose_em = 1.;
            for (at, g) in text.grapheme_indices(true) {
                rows.add(g, 0, at, at + g.len(), if g == "A" { 0.25 } else { 1. }, 0.);
            }
            let lines = rows.finish();
            assert_eq!(lines.len(), 2);
            assert_eq!(lines[0].width, 2.5);
            assert_eq!(lines[0].stops.last().unwrap().byte, "甲乙。".len());
            assert_eq!(lines[1].stops[0].byte, "甲乙。".len());
        }
    }

    #[test]
    fn read_only_styled_runs_reflow_when_the_caption_changes_in_place() {
        use crate::palette::ThemeName;
        use cpui::{App, Context, Offscreen};

        struct Caption {
            runs: Vec<Value>,
            rows: Vec<String>,
        }
        impl App for Caption {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = ThemeName::ChenGuang.palette();
                let base = Style::base(16., false, palette.muted);
                let width = 3. * ui.measure_text(font(base), "山")
                    + ui.measure_text(font(Style::base(16., true, palette.muted)), "林")
                    + 1.;
                ui.column().w(width).children(|ui| {
                    let style = TextStyle {
                        base,
                        alignment: "center",
                        line_spacing: 1.6,
                        render_math: false,
                        font_revision: 0,
                    };
                    self.rows = text_rows(ui, &self.runs, style, palette)
                        .into_iter()
                        .map(|row| row.into_iter().map(|(_, text)| text).collect())
                        .collect();
                });
            }
        }
        let mut caption = Caption {
            runs: vec![
                json!({"type":"text","text":"山山山"}),
                json!({"type":"text","text":"林","marks":[{"type":"bold"}]}),
                json!({"type":"text","text":"。"}),
            ],
            rows: Vec::new(),
        };
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(320., 200., 1.).unwrap();
        for _ in 0..3 {
            cx.frame(&mut target, &mut caption);
        }
        assert_eq!(caption.rows, ["山山山", "林。"]);
        caption.runs[0]["text"] = json!("山");
        cx.frame(&mut target, &mut caption);
        assert_eq!(caption.rows, ["山林。"]);
    }

    #[test]
    fn emergency_breaks_keep_punctuation_and_graphemes_intact() {
        assert_eq!(lines(&["abcd!"], 4), ["abc", "d!"]);
        assert_eq!(lines(&["汉。"], 1), ["汉", "。"]);
        assert_eq!(lines(&["甲乙👩‍💻！"], 3), ["甲乙", "👩‍💻！"]);
        let text = "界".repeat(2_000) + "。";
        let result = lines(&[&text], 10);
        assert_eq!(result.concat(), text);
        assert_eq!(result.last().unwrap(), "界。");
    }
}
