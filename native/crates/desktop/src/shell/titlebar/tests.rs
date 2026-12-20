use super::*;
use crate::{
    format::{FileFormat, FileKind},
    palette::ThemeName,
};
use cpui::{App, Context, Offscreen};

struct Strip(Desktop);

impl App for Strip {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.0.synchronize_panes();
        self.0
            .tab_strip(ui, self.0.panes.active, ui.window_size().0, HEADER, ThemeName::ChenGuang.palette());
    }
}

fn position(cx: &Context, name: &str) -> Option<(f32, f32)> {
    cx.accessibility().nodes.iter().find_map(|(_, node)| {
        if node.label() != Some(name) {
            return None;
        }
        let rect = node.bounds()?;
        Some((rect.x0 as f32, rect.x1 as f32))
    })
}

#[test]
fn mixed_widths_fit_before_reserving_a_menu_and_keep_short_names_intact() {
    let mut widths = [146., 302., 121., 130., 285.];
    let track = TabTrack::fit(&mut widths, 806.);
    assert_eq!(track.viewport, 806.);
    assert_eq!(track.extent, track.viewport);
    assert_eq!(&widths[2..4], &[121., 130.]);
    assert!(widths[1] >= TAB_COMPACT && widths[4] >= TAB_COMPACT);
    let mut wide = [146., 302., 121., 130.];
    let track = TabTrack::fit(&mut wide, 806.);
    assert_eq!(wide[1], 302.);
    assert!(track.extent < 806.);
}

#[test]
fn both_wheel_axes_browse_tabs_without_switching_and_activation_reveals_the_document() {
    let mut desktop = Desktop::new(Vec::new(), false);
    desktop.tabs = (1..=14)
        .map(|i| {
            let mut tab = Tab::draft(i, FileFormat::draft(FileKind::Markdown));
            tab.title = format!("long-document-{i}.md");
            tab
        })
        .collect();
    desktop.active = Some(14);
    let mut app = Strip(desktop);
    let mut cx = Context::new(ThemeName::ChenGuang.theme());
    let mut surface = Offscreen::new(840., 160., 1.).unwrap();
    for _ in 0..4 {
        cx.frame(&mut surface, &mut app);
    }
    let menu = position(&cx, "所有标签").unwrap();
    let plus = position(&cx, "新建或打开").unwrap();
    let last = position(&cx, "long-document-14.md").unwrap();
    assert!(
        last.0 > 0. && last.1 <= menu.0 && menu.0 - last.1 < 18.,
        "{last:?} {menu:?}"
    );
    cx.input.pointer = Some((360., 18.));
    cx.frame(&mut surface, &mut app);
    for horizontal in [false, true] {
        let delta = if horizontal {
            &mut cx.input.scroll_x
        } else {
            &mut cx.input.scroll
        };
        *delta = -4000.;
        for _ in 0..4 {
            cx.frame(&mut surface, &mut app);
        }
        assert_eq!(app.0.active, Some(14));
        let first = position(&cx, "long-document-1.md").unwrap();
        assert!((first.0 - TAB_EDGE).abs() < 1.);
        assert_eq!(position(&cx, "所有标签"), Some(menu));
        assert_eq!(position(&cx, "新建或打开"), Some(plus));
        cx.input.scroll_x = 4000.;
        for _ in 0..3 {
            cx.frame(&mut surface, &mut app);
        }
        assert_eq!(position(&cx, "long-document-14.md"), Some(last));
    }
    app.0.active = Some(1);
    for _ in 0..3 {
        cx.frame(&mut surface, &mut app);
    }
    assert!(position(&cx, "long-document-1.md").unwrap().0 >= 0.);
    let second = cx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some("long-document-2.md"))
                .then(|| node.bounds())
                .flatten()
        })
        .unwrap();
    cx.input.pointer = Some((
        ((second.x0 + second.x1) * 0.5) as f32,
        ((second.y0 + second.y1) * 0.5) as f32,
    ));
    cx.frame(&mut surface, &mut app);
    cx.input.down = true;
    cx.input.pressed = true;
    cx.frame(&mut surface, &mut app);
    cx.input.down = false;
    cx.input.released = true;
    cx.frame(&mut surface, &mut app);
    cx.frame(&mut surface, &mut app);
    assert_eq!(app.0.active, Some(2), "{second:?}");
}

#[test]
fn narrow_strips_keep_the_current_tab_directly_closable() {
    for (width, show_plus) in [(170., true), (68., false)] {
        let mut desktop = Desktop::new(Vec::new(), false);
        desktop.tabs = (1..=2)
            .map(|id| {
                let mut tab = Tab::draft(id, FileFormat::draft(FileKind::Markdown));
                tab.title = format!("long-document-for-the-narrow-pane-{id}.md");
                tab
            })
            .collect();
        desktop.active = Some(2);
        let mut app = Strip(desktop);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(width, 160., 1.).unwrap();
        for _ in 0..4 {
            cx.frame(&mut surface, &mut app);
        }

        let tab = position(&cx, "long-document-for-the-narrow-pane-2.md").unwrap();
        let close = position(&cx, "关闭标签").unwrap();
        let menu = position(&cx, "所有标签").unwrap();
        assert!(tab.0 <= close.0 && close.1 <= tab.1 && tab.1 <= menu.0);
        assert_eq!(close.1 - close.0, TAB_CLOSE);
        assert!(menu.1 <= width);
        assert_eq!(position(&cx, "新建或打开").is_some(), show_plus);

        cx.input.pointer = Some(((close.0 + close.1) / 2., HEADER / 2.));
        cx.frame(&mut surface, &mut app);
        cx.input.down = true;
        cx.input.pressed = true;
        cx.frame(&mut surface, &mut app);
        cx.input.down = false;
        cx.input.released = true;
        cx.frame(&mut surface, &mut app);
        assert!(app.0.tab(2).is_none());
        assert!(app.0.tab(1).is_some());
    }
}
