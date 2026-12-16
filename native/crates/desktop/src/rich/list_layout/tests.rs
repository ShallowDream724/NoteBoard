use super::*;
use crate::{palette::ThemeName, rich::RichView};
use cpui::{App, Context, Offscreen};
use noteboard_document::{Document, Format, NumberingEdit, SemanticAnchor};

struct Page {
    view: RichView,
    doc: Document,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.view.show(
            ui,
            &self.doc,
            self.doc.revision(),
            0,
            0,
            ThemeName::ChenGuang.palette(),
            550.,
            None,
        );
    }
}

impl Page {
    fn new(raw: &str) -> Self {
        Self {
            view: RichView::new(),
            doc: Document::open(Format::Markdown, raw),
        }
    }

    fn render(&mut self, size: u16, spacing: f64) -> Offscreen {
        let mut settings = noteboard_settings::Settings::default();
        settings.typography.content_font_size = size.into();
        settings.typography.content_line_height = spacing;
        self.view.configure(Presentation::new(&settings));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut image = Offscreen::new(580., 550., 1.).unwrap();
        for _ in 0..5 {
            context.frame(&mut image, self);
        }
        image
    }

    fn caret(&self, path: &[usize]) -> Rect {
        let at = SemanticAnchor {
            block_index: 0,
            path: path.to_vec(),
            byte_in_value: 0,
        };
        self.view
            .editor
            .caret_rect(&at)
            .unwrap_or_else(|| panic!("missing {at:?} in {:?}", self.doc.source()))
    }
}

// Probe actual ink, independent of the platform's particular font or antialiasing.
fn ink(image: &Offscreen, line: Rect, left: f32, right: f32) -> (i32, i32) {
    let snapshot = image.snapshot();
    let mut rows = (line.y.round() as i32..line.bottom().round() as i32).filter(|&y| {
        let offset = y as usize * snapshot.width as usize;
        snapshot.pixels[offset + left.max(0.).round() as usize..offset + right.round() as usize]
            .iter()
            // The unchecked outline mixes #e5e7eb and #94a3b8 on white.
            .any(|pixel| pixel >> 16 & 255 < 230)
    });
    let top = rows
        .next()
        .unwrap_or_else(|| panic!("missing ink in {line:?}, {left}..{right}"));
    (top, rows.next_back().unwrap_or(top))
}

#[test]
fn numbers_and_matching_text_share_the_baseline_on_headings_and_paragraphs() {
    let mut page = Page::new("1. # 1\n2. 2\n3. ### 3\n");
    for (size, spacing) in [(16, 1.8), (24, 2.3)] {
        let image = page.render(size, spacing);
        let lines = [
            page.caret(&[0, 1, 0]),
            page.caret(&[1, 0, 0]),
            page.caret(&[2, 1, 0]),
        ];
        assert!(lines[0].h > lines[2].h);
        assert!((lines[1].h - size as f32 * spacing as f32).abs() < 0.1);
        for line in lines {
            assert!((line.x - lines[0].x).abs() < 0.5);
            let marker = ink(&image, line, line.x - size as f32 * 3.0, line.x - 2.);
            let body = ink(&image, line, line.x, line.x + size as f32 * 1.5);
            assert!(
                (marker.0 - body.0).abs() <= 1 && (marker.1 - body.1).abs() <= 1,
                "different ink rows at {size}px, {line:?}: {marker:?} vs {body:?}"
            );
        }
    }
}

#[test]
fn entering_the_tenth_item_keeps_the_text_column_and_wrapped_lines_clear() {
    let mut page = Page::new("9. first");
    page.render(18, 1.7);
    let before = page.caret(&[0, 0, 0]);
    let mut page = Page::new(&format!("9. {}\n10. next\n11.\n", "word ".repeat(18)));
    let image = page.render(18, 1.7);
    let top = page.caret(&[0, 0, 0]);
    let next = page.caret(&[1, 0, 0]);
    let empty = page.caret(&[2, 0]);
    assert!(next.y > top.y + top.h * 2.);
    assert!(
        [top, next, empty]
            .iter()
            .all(|line| (line.x - before.x).abs() < 0.5)
    );
    for line in [top, next, empty] {
        ink(&image, line, line.x - 42., line.x - 2.);
    }
    let second = Rect::new(top.x, top.bottom(), top.w, top.h);
    ink(&image, second, top.x, top.x + 12.);
}

#[test]
fn nested_bullets_and_task_boxes_are_centered_on_their_own_first_lines() {
    let mut page = Page::new("- parent\n  - [ ] child\n  - [x] done\n");
    let image = page.render(20, 2.1);
    let parent = page.caret(&[0, 0, 0]);
    let child = page.caret(&[0, 1, 0, 0, 0]);
    let done = page.caret(&[0, 1, 1, 0, 0]);
    assert!((child.x - done.x).abs() < 0.5);
    assert!((28.0..=45.).contains(&(child.x - parent.x)));
    for line in [parent, child, done] {
        let (top, bottom) = ink(&image, line, line.x - 36., line.x - 2.);
        assert!(((top + bottom + 1) as f32 - (line.y + line.bottom())).abs() <= 3.);
    }
}

#[test]
fn wide_labels_stay_on_one_line_and_share_a_column_across_digit_changes() {
    use NumberingStyle::*;
    for style in [
        Decimal, Circle, Box, Chinese, Paren, UpperRoman, LowerRoman, UpperAlpha, LowerAlpha,
    ] {
        let mut page = Page::new("99. first\n100. second\n");
        let start = page.doc.semantic_anchor_at(4).unwrap();
        page.doc
            .edit_numbering(&start, &start, NumberingEdit::Style(style))
            .unwrap();
        let image = page.render(16, 1.3);
        let first = page.caret(&[0, 0, 0]);
        let second = page.caret(&[1, 0, 0]);
        assert!((second.x - first.x).abs() < 0.5, "{style:?}");
        assert!(second.y - first.y < first.h * 1.5, "{style:?}");
        for line in [first, second] {
            ink(&image, line, line.x - 120., line.x - 2.);
        }
    }
}
