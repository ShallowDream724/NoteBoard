//! File dialogs: requests leave in the frame output, results return in a later frame's input.

use std::path::PathBuf;

use cpui::{App, Context, FileDialog, FileDialogKind, Offscreen, Rect, Theme, Ui};

#[derive(Default)]
struct Page {
    open: Rect,
    opened: Vec<PathBuf>,
    other: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let open = ui.button("打开").response();
        self.open = open.rect();
        if open.clicked() {
            let dialog = FileDialog::open_files().filter("文本", &["txt"]);
            ui.show_file_dialog("open", dialog);
        }
        if let Some(paths) = ui.file_dialog_result("open") {
            self.opened.extend_from_slice(paths);
        }
        self.other += u32::from(ui.file_dialog_result("save").is_some());
    }
}

#[test]
fn a_click_requests_the_dialog_once_and_the_result_comes_back_by_key() {
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let (mut ctx, mut app) = (Context::new(Theme::light()), Page::default());
    assert_eq!(ctx.frame(&mut target, &mut app).file_dialog, None);

    let center = (app.open.x + 4.0, app.open.y + 4.0);
    ctx.input.pointer = Some(center);
    ctx.input.pressed = true;
    assert_eq!(ctx.frame(&mut target, &mut app).file_dialog, None);
    ctx.input.released = true;
    let (id, dialog) = ctx.frame(&mut target, &mut app).file_dialog.unwrap();
    assert_eq!(dialog.kind, FileDialogKind::OpenFiles);
    assert_eq!(dialog.filters[0].extensions, ["txt"]);
    assert_eq!(ctx.frame(&mut target, &mut app).file_dialog, None);

    let paths = vec![PathBuf::from("/a.txt"), PathBuf::from("/b.txt")];
    ctx.input.file_dialog = Some((id, paths.clone()));
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    assert_eq!(
        app.opened, paths,
        "the result goes only to the same key, and only once"
    );
    assert_eq!(app.other, 0);
}
