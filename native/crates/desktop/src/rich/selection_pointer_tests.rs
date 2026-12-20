use super::{tests::Pane, *};
use crate::{palette::ThemeName, rich::RichView};
use cpui::{Context, Offscreen};
use noteboard_document::Format;

struct Page {
    pane: Pane,
    cx: Context,
    target: Offscreen,
}

impl Page {
    fn new(source: &str) -> Self {
        let mut page = Self {
            pane: Pane {
                view: RichView::new(),
                document: Document::open(Format::Markdown, source),
                action: None,
            },
            cx: Context::new(ThemeName::ChenGuang.theme()),
            target: Offscreen::new(520., 420., 1.).unwrap(),
        };
        for _ in 0..4 {
            page.frame();
        }
        page
    }

    fn frame(&mut self) {
        self.cx.frame(&mut self.target, &mut self.pane);
    }

    fn editor(&self) -> &Editor {
        &self.pane.view.editor
    }

    fn selected(&self) -> String {
        let (a, b) = self.editor().selection().unwrap();
        let (from, to) = ordered(a, b);
        self.pane.document.rich_selection_text(from, to).unwrap()
    }

    fn point(&self, region: usize, child: usize, byte: usize, fraction: f32) -> (f32, f32) {
        let region = &self.editor().regions[region];
        for (row, line) in region.layout.lines.iter().enumerate() {
            for pair in line.stops.windows(2) {
                if pair[0].child == Some(child) && pair[0].byte == byte && pair[0].x < pair[1].x {
                    return (
                        region.rect.x
                            + line.origin
                            + pair[0].x
                            + fraction * (pair[1].x - pair[0].x),
                        region.rect.y + region.layout.line_height * (row as f32 + 0.5),
                    );
                }
            }
        }
        panic!("missing text under pointer");
    }

    fn press(&mut self, point: (f32, f32)) {
        self.cx.input.pointer = Some(point);
        self.frame();
        self.cx.input.down = true;
        self.cx.input.pressed = true;
        self.frame();
    }

    fn release(&mut self) {
        self.cx.input.down = false;
        self.cx.input.released = true;
        self.frame();
    }

    fn click(&mut self, point: (f32, f32)) {
        self.press(point);
        self.release();
    }
}

#[test]
fn selects_across_marks_on_press_and_drags_whole_words_in_both_directions() {
    let mut page = Page::new("alpha **note**board, omega");
    let point = page.point(0, 1, 3, 0.8);
    page.click(point);
    page.press(point);
    assert_eq!(page.selected(), "noteboard");
    let body = Rect::new(0., 0., 520., 420.);
    assert!(page.editor().selection_rect(body).is_none());
    page.cx.input.pointer = Some(page.point(0, 2, 8, 0.2));
    page.frame();
    assert_eq!(page.selected(), "noteboard, omega");
    page.cx.input.pointer = Some(page.point(0, 0, 3, 0.8));
    page.frame();
    assert_eq!(page.selected(), "alpha noteboard");
    page.cx.input.pointer = Some(point);
    page.release();
    assert_eq!(page.selected(), "noteboard");
    assert!(page.editor().selection_rect(body).is_some());
    page.cx.input.text.push_str("paper");
    page.frame();
    let Some(RichAction::WriteText { from, to, text, .. }) = page.pane.action else {
        panic!("typing must replace the selected word");
    };
    assert_eq!((from.path, from.byte_in_value), (vec![1], 0));
    assert_eq!((to.path, to.byte_in_value), (vec![2], 5));
    assert_eq!(text, "paper");
}

#[test]
fn both_halves_of_a_han_character_select_its_word_without_punctuation() {
    for (byte, fraction, expected) in [(3, 0.2, "中国"), (3, 0.8, "中国"), (6, 0.8, "，")] {
        let mut page = Page::new("中国，北京");
        let point = page.point(0, 0, byte, fraction);
        page.click(point);
        page.click(point);
        assert_eq!(page.selected(), expected);
    }
}

#[test]
fn repeated_clicks_select_just_one_wrapped_paragraph_or_table_cell() {
    let paragraph = "one two three four five six seven eight nine ten ".repeat(3);
    let mut page = Page::new(&format!("before\n\n{}\n\nafter", paragraph.trim_end()));
    assert!(page.editor().regions[1].layout.lines.len() > 1);
    let point = page.point(1, 0, 60, 0.3);
    for count in 1..=4 {
        page.click(point);
        if count >= 3 {
            assert_eq!(page.selected(), paragraph.trim_end());
        }
    }
    let mut page = Page::new("| A | B |\n| --- | --- |\n| two words | next cell |");
    let point = page.point(2, 0, 1, 0.3);
    for _ in 0..3 {
        page.click(point);
    }
    assert_eq!(page.selected(), "two words");
}

#[test]
fn shift_keeps_the_existing_anchor_during_a_repeat_press() {
    let mut page = Page::new("alpha beta");
    let point = page.point(0, 0, 7, 0.2);
    page.click(point);
    let from = page.pane.document.semantic_anchor_at(0).unwrap();
    page.pane.view.editor.set_caret(from);
    page.cx.input.shift = true;
    page.click(point);
    assert_eq!(page.selected(), "alpha b");
}

#[test]
fn repeated_arrows_in_one_frame_visit_each_grapheme_and_paragraph_boundary() {
    let mut page = Page::new("甲乙丙丁\n\n戊己庚");
    page.click(page.point(0, 0, 0, 0.1));
    for (key, block, byte) in [
        (Key::Right, 0, "甲乙丙".len()),
        (Key::Right, 1, "戊".len()),
        (Key::Left, 0, "甲乙丙".len()),
    ] {
        page.cx.input.keys.extend([key; 3]);
        page.frame();
        let (a, b) = page.editor().selection().unwrap();
        assert_eq!(a, b);
        assert_eq!((b.block_index, b.byte_in_value), (block, byte));
    }
}

#[test]
fn text_edges_clamp_to_visible_graphemes() {
    let mut page = Page::new("first last");
    let first = page.point(0, 0, 0, 0.0);
    let last = page.point(0, 0, 9, 1.0);
    for (point, expected) in [(first, "first"), (last, "last")] {
        page.click(point);
        page.click(point);
        assert_eq!(page.selected(), expected);
    }
}

#[test]
fn stops_and_pointer_hits_follow_the_drawn_run_across_adjacent_marks() {
    struct Paragraph;
    impl cpui::App for Paragraph {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = ThemeName::ChenGuang.palette();
            let style = TextStyle {
                base: Style::base(17., false, palette.ink),
                alignment: "left",
                line_spacing: 1.6,
                render_math: false,
                font_revision: 0,
            };
            for text in ["事情？（是否缺我）", "看《〈山海经〉》的注释", "他说：“你好。”", "试试👩‍💻，e\u{301}。"] {
                let nodes = [json!({"type":"text", "text":text})];
                let layout = Layout::measure(ui, &nodes, style, palette, 520., &[], &[], true);
                let region = Region {
                    block: 0,
                    band: 0,
                    path: vec![],
                    rect: Rect::new(0., 0., 520., layout.line_height),
                    layout: Arc::new(layout),
                };
                let line = &region.layout.lines[0];
                assert_eq!(line.stops.len(), text.graphemes(true).count() + 1);
                let width = ui.measure_text(font(style.base), text);
                assert!((line.width - width).abs() < 0.1, "{text}: {} vs {width}", line.width);
                if let Some(pos) = text.find('是') {
                    let at = ui.measure_text(font(style.base), &text[..pos]);
                    assert_eq!(region.hit(at, 10.).byte_in_value, pos);
                    assert!((line.stops.iter().find(|s| s.byte == pos).unwrap().x - at).abs() < 0.1);
                }
            }
        }
    }
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(560., 100., 2.).unwrap();
    cx.frame(&mut target, &mut Paragraph);
}

#[test]
fn blank_rows_keep_their_caret_and_belong_to_the_paragraph() {
    struct BlankRows;
    impl cpui::App for BlankRows {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = ThemeName::ChenGuang.palette();
            let style = TextStyle {
                base: Style::base(16., false, palette.ink),
                alignment: "left",
                line_spacing: 1.5,
                render_math: false,
                font_revision: 0,
            };
            for text in ["", "\n", "word\n\n"] {
                let nodes = [json!({"type":"text", "text":text})];
                let layout = Layout::measure(ui, &nodes, style, palette, 300., &[], &[], true);
                let height = layout.lines.len() as f32 * layout.line_height;
                let region = Region {
                    block: 0,
                    band: 0,
                    path: vec![],
                    rect: Rect::new(0., 0., 300., height),
                    layout: Arc::new(layout),
                };
                let mut editor = Editor::default();
                for presses in 2..=3 {
                    editor.press_text(&region, &nodes, (1., height - 1.), presses, false);
                    let (a, b) = editor.selection().unwrap();
                    assert_eq!(a.byte_in_value, if presses == 2 { text.len() } else { 0 });
                    assert_eq!(b.path, [0]);
                    assert_eq!(b.byte_in_value, text.len());
                }
            }
        }
    }
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(320., 160., 1.).unwrap();
    cx.frame(&mut target, &mut BlankRows);
}
