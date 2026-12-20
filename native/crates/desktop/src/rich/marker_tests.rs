use crate::{
    palette::ThemeName,
    rich::{RichAction, RichView, assets, navigation::NavigationAction},
    test_support::snapshot,
};
use cpui::{App, Context, Offscreen, Rect, Ui};
use noteboard_document::{Document, Format, authored_block};
use serde_json::json;
use std::time::{Duration, Instant};

const MARK: &str = "在书签面板查看";

struct Note {
    view: RichView,
    document: Document,
    action: Option<RichAction>,
}

impl Note {
    fn new(source: &str) -> Self {
        let document = Document::open(Format::Markdown, source);
        let mut view = RichView::new();
        for block in document.block_slice() {
            let at = block.range.start;
            view.navigate(NavigationAction::Bookmark, at..at, &document);
        }
        Self {
            view,
            document,
            action: None,
        }
    }

    fn frames(&mut self, cx: &mut Context, target: &mut Offscreen) {
        if self.view.navigation.pinned() {
            self.view.toggle_outline(&self.document);
        }
        for _ in 0..5 {
            cx.frame(target, self);
        }
    }
}

impl App for Note {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.view.show(
            ui,
            &self.document,
            self.document.revision(),
            0,
            0,
            ThemeName::ChenGuang.palette(),
            780.,
            None,
        ) {
            self.action = Some(action);
        }
    }
}

fn bounds(cx: &Context, label: &str) -> Vec<Rect> {
    let mut rects: Vec<_> = cx
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let rect = node.bounds()?;
            (node.label() == Some(label)).then(|| {
                Rect::new(
                    rect.x0 as f32,
                    rect.y0 as f32,
                    rect.width() as f32,
                    rect.height() as f32,
                )
            })
        })
        .collect();
    rects.sort_by(|a, b| a.y.total_cmp(&b.y));
    rects
}

#[test]
fn bookmarks_follow_content_edges_and_the_selected_text() {
    let disclosure = authored_block(&json!({
        "type":"disclosure","attrs":{"title":"查阅详情","open":false},
        "content":[{"type":"paragraph","content":[{"type":"text","text":"附录"}]}]
    }));
    let mut note = Note::new(&format!(
        "# 阅读笔记\n\n把这一处细节留给下次阅读。\n\n> [!NOTE]\n> 可以用颜色区分不同的主题。\n\n{disclosure}\n\n| 日期 | 进度 |\n|---|---|\n| 周一 | 完成 |\n\n```rust\nlet n = 42;\n```"
    ));
    let start = note.document.source().find("这一处").unwrap();
    let end = start + "这一处细节".len();
    note.view
        .navigate(NavigationAction::Bookmark, start..end, &note.document);
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(620., 780., 1.).unwrap();
    note.frames(&mut cx, &mut target);
    snapshot(&target, "bookmark-blocks.png");
    let mut marks = bounds(&cx, MARK);
    assert_eq!(marks.len(), 7, "{marks:?}");
    let caret = note
        .view
        .editor
        .caret_rect(&note.document.semantic_anchor_at(end).unwrap())
        .unwrap();
    let inline = marks.remove(
        marks
            .iter()
            .position(|r| r.x >= caret.x && r.x < caret.x + 3.)
            .unwrap(),
    );
    assert!(inline.y >= caret.y && inline.bottom() <= caret.bottom());
    let text = bounds(&cx, "正文段落");
    for (line, mark) in text.iter().zip(&marks).take(2) {
        assert!(mark.x > line.right() && mark.y >= line.y && mark.bottom() <= line.bottom());
    }
    let appearance = bounds(&cx, "提示块外观")[0];
    assert!(appearance.right() < marks[2].x);
    let toggle = bounds(&cx, "展开内容")[0];
    assert!((toggle.y + toggle.h * 0.5 - marks[3].y - marks[3].h * 0.5).abs() < 2.);
    let table = marks[4];
    let last_cell = text
        .iter()
        .filter(|r| r.y < table.bottom() && r.bottom() > table.y)
        .map(|r| r.right())
        .reduce(f32::max)
        .unwrap();
    assert!(
        table.x > last_cell && table.x - last_cell < 30.,
        "{last_cell} {table:?}"
    );
    let copy = bounds(&cx, "复制代码内容")[0];
    assert!(bounds(&cx, "自动换行")[0].right() < marks[5].x && marks[5].right() < copy.x);
    cx.input.pointer = Some((table.x + 10., table.y + 10.));
    note.frames(&mut cx, &mut target);
    cx.input.down = true;
    cx.input.pressed = true;
    cx.frame(&mut target, &mut note);
    cx.input.down = false;
    cx.input.released = true;
    cx.frame(&mut target, &mut note);
    assert!(matches!(
        note.action,
        Some(RichAction::Navigate(NavigationAction::OpenBookmark(_)))
    ));
}

#[test]
fn passive_pane_preserves_annotated_text_blur_and_table_caption_layout() {
    let source = r"前半段文字会随窗口宽度自然换行，接下来是\note{这里的批注}{补充例题的条件。}。例题答案是\blur{三十六}，这里还有同一段里的普通文字。

::: table center layout=grid
| 甲 | 乙 |
| 5 | 9 |

表格说明
:::

后面的段落。";
    let mut document = Document::empty(Format::NoteBoard);
    document.set_source(source).unwrap();
    let mut note = Note { view: RichView::new(), document, action: None };
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(420., 780., 1.).unwrap();
    note.frames(&mut cx, &mut target);

    let paragraphs = bounds(&cx, "正文段落");
    let tail_rect = paragraphs.last().unwrap();
    assert!(paragraphs[0].h > tail_rect.h);
    assert!(bounds(&cx, "表格说明")[0].bottom() < tail_rect.y);
    assert_eq!(bounds(&cx, "补充说明").len(), 1);
    let body_pixels = |target: &Offscreen| {
        let image = target.snapshot();
        let width = image.width as usize;
        let top = paragraphs[0].y.floor() as usize;
        let bottom = tail_rect.bottom().ceil() as usize;
        image.pixels[top * width..bottom * width].to_vec()
    };
    let active = body_pixels(&target);

    note.view.set_pane_passive(true);
    let tail = source.find("后面的段落").unwrap();
    let block = note.document.semantic_anchor_at(tail).unwrap().block_index;
    note.view.focus_at_source(&note.document, tail);
    note.frames(&mut cx, &mut target);
    assert!(bounds(&cx, "正文段落").is_empty());
    assert!(bounds(&cx, "补充说明").is_empty());
    assert!(body_pixels(&target) == active, "passive rendering changed the document body");
    cx.input.text.push_str("不应落进被动窗格");
    assert!(!cx.frame(&mut target, &mut note).ime);
    assert!(note.view.editor.keyboard_block().is_none());
    assert!(note.action.is_none());

    note.view.set_pane_passive(false);
    note.frames(&mut cx, &mut target);
    assert_eq!(note.view.editor.keyboard_block(), Some(block));
    assert_eq!(bounds(&cx, "正文段落"), paragraphs);
}

#[test]
fn trailing_selection_bookmark_stays_inside_right_aligned_text() {
    let text = "选取最后几个字时，换行后的标记应该保留在段落范围内。";
    let mut note = Note::new(&authored_block(&json!({
        "type":"paragraph","attrs":{"textAlign":"right"},
        "content":[{"type":"text","text":text}]
    })));
    let block = &note.document.block_slice()[0];
    let start = block
        .source_byte_at(&[0], text.find("范围").unwrap())
        .unwrap();
    let end = block.source_byte_at(&[0], text.len()).unwrap();
    note.view
        .navigate(NavigationAction::Bookmark, start..end, &note.document);
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(360., 780., 1.).unwrap();
    note.frames(&mut cx, &mut target);
    let text = bounds(&cx, "正文段落")[0];
    let marks = bounds(&cx, MARK);
    assert_eq!(marks.len(), 2, "{marks:?}");
    assert!(marks[0].x > text.right() && marks[1].y > marks[0].bottom());
    assert!(
        (0.0..3.).contains(&(text.right() - marks[1].right())),
        "{marks:?} {text:?}"
    );
}

#[test]
fn bookmark_on_aligned_photo_clears_the_hover_toolbar() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("sky.png");
    image::RgbaImage::from_pixel(320, 180, image::Rgba([52, 116, 155, 255]))
        .save(&file)
        .unwrap();
    let src = reqwest::Url::from_file_path(&file).unwrap().to_string();
    let key = assets::Key::photo(&src, None).unwrap();
    for (align, width) in [
        ("left", "50%"),
        ("center", "50%"),
        ("right", "50%"),
        ("left", "25%"),
    ] {
        let mut note = Note::new(&authored_block(&json!({
            "type":"image","attrs":{"src":src,"width":width,"align":align,"alt":"海面"}
        })));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 780., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !assets::ready(&key) {
            note.frames(&mut cx, &mut target);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        note.frames(&mut cx, &mut target);
        let frame = bounds(&cx, "海面")[0];
        let mark = bounds(&cx, MARK)[0];
        assert!(
            (0.0..12.).contains(&(frame.right() - mark.right())),
            "{align}: {frame:?} {mark:?}"
        );
        assert!((0.0..12.).contains(&(mark.y - frame.y)));
        cx.input.pointer = Some((frame.x + 12., frame.y + 12.));
        note.frames(&mut cx, &mut target);
        if align == "center" {
            snapshot(&target, "bookmark-aligned-photo.png");
        }
        assert_eq!(bounds(&cx, MARK)[0], mark);
        if width == "25%" {
            let more = bounds(&cx, "更多图片操作")[0];
            assert!(bounds(&cx, "编辑图片")[0].x >= frame.x && more.right() < mark.x);
            cx.input.pointer = Some((more.x + 5., more.y + 5.));
            note.frames(&mut cx, &mut target);
            cx.input.pressed = true;
            cx.input.down = true;
            cx.frame(&mut target, &mut note);
            cx.input.released = true;
            cx.input.down = false;
            note.frames(&mut cx, &mut target);
            cx.input.pointer = Some((frame.x, frame.bottom() + 30.));
            note.frames(&mut cx, &mut target);
            snapshot(&target, "bookmark-compact-photo.png");
            assert!(!bounds(&cx, "删除图片").is_empty());
        } else {
            assert!(bounds(&cx, "删除图片")[0].right() < mark.x);
        }
    }
}
