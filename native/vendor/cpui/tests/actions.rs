//! Actions and keymaps: triggering, what blocks keys, and reading and writing key text.

use cpui::{
    Action, App, Context, Key, KeyCode, Keymap, KeymapProblem, Mods, Offscreen, Rect, Shortcut,
    Theme, Ui,
};

cpui::actions! {
    enum Command {
        Save = "save",
        Rescan = "rescan",
        SelectAll = "select-all",
        Next = "next",
    }
}

#[derive(Default)]
struct Editor {
    text: String,
    busy: bool,
    dialog: bool,
    /// Query the action after declaring the button.
    query_after: bool,
    /// Triggered by `Ui::trigger` next frame.
    palette: Option<Command>,
    counts: [u32; 4],
    in_dialog: u32,
    save_key: Option<Shortcut>,
    passes: u32,
    save: Rect,
    rescan: Rect,
    input: Rect,
}

impl Editor {
    fn handle(&mut self, ui: &Ui<'_>) {
        for &command in Command::all() {
            if ui.action(command) {
                self.counts[command as usize] += 1;
            }
        }
    }

    fn count(&self, command: Command) -> u32 {
        self.counts[command as usize]
    }
}

impl App for Editor {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.passes += 1;
        ui.set_action_enabled(Command::Rescan, !self.busy);
        if let Some(command) = self.palette.take() {
            ui.trigger(command);
        }
        if !self.query_after {
            self.handle(ui);
        }
        self.save_key = ui.key_for(Command::Save);
        self.save = ui.button("保存").action(Command::Save).response().rect();
        self.rescan = ui.button("重新扫描").action(Command::Rescan).response().rect();
        self.input = ui.text_input(&mut self.text).response().rect();
        if self.dialog {
            ui.open_dialog("dialog");
        }
        let mut in_dialog = 0;
        ui.dialog("dialog").title("对话框").children(|ui| {
            in_dialog += u32::from(ui.action(Command::Next));
        });
        self.in_dialog += in_dialog;
        self.dialog = ui.is_dialog_open("dialog");
        if self.query_after {
            self.handle(ui);
        }
    }
}

struct Driver {
    target: Offscreen,
    ctx: Context,
    app: Editor,
}

impl Driver {
    fn new(app: Editor) -> Driver {
        let mut ctx = Context::new(Theme::light());
        ctx.set_keymap(
            Keymap::new()
                .bind("mod-s", Command::Save)
                .bind("f5", Command::Rescan)
                .bind("mod-r", Command::Rescan)
                .bind("mod-a", Command::SelectAll)
                .bind("j", Command::Next),
        );
        let mut d = Driver {
            target: Offscreen::new(400.0, 400.0, 1.0).unwrap(),
            ctx,
            app,
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.app);
    }

    /// Presses `shortcut`, then draws an idle frame.
    fn press(&mut self, shortcut: Shortcut) {
        self.ctx.input.shortcuts.push(shortcut);
        if let Some(key) = editing_key(shortcut) {
            self.ctx.input.keys.push(key);
        }
        self.frame();
        self.frame();
    }

    fn click(&mut self, r: Rect) {
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frame();
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frame();
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frame();
        self.frame();
    }
}

/// The editing key a host sends with a shortcut; only select all is needed.
fn editing_key(shortcut: Shortcut) -> Option<Key> {
    (shortcut == Shortcut::command('a')).then_some(Key::SelectAll)
}

#[test]
fn a_key_triggers_its_action_once() {
    for query_after in [false, true] {
        let mut d = Driver::new(Editor {
            query_after,
            ..Editor::default()
        });
        d.press(Shortcut::command('s'));
        assert_eq!(
            d.app.count(Command::Save),
            1,
            "query after the button: {query_after}"
        );
        d.press(Shortcut::new(Key::F5));
        d.press(Shortcut::command('r'));
        assert_eq!(d.app.count(Command::Rescan), 2);
        d.press(Shortcut::command('s').shift());
        assert_eq!(
            d.app.count(Command::Save),
            1,
            "with Shift held it is a different key"
        );
    }
}

#[test]
fn a_bound_button_triggers_its_action_once() {
    for query_after in [false, true] {
        let mut d = Driver::new(Editor {
            query_after,
            ..Editor::default()
        });
        d.click(d.app.save);
        assert_eq!(
            d.app.count(Command::Save),
            1,
            "query after the button: {query_after}"
        );
        assert_eq!(d.app.count(Command::Rescan), 0);
    }
}

#[test]
fn a_disabled_action_ignores_keys_and_disables_its_buttons() {
    let mut d = Driver::new(Editor {
        busy: true,
        ..Editor::default()
    });
    d.press(Shortcut::new(Key::F5));
    d.click(d.app.rescan);
    assert_eq!(d.app.count(Command::Rescan), 0);
    d.app.busy = false;
    d.frame();
    d.press(Shortcut::new(Key::F5));
    d.click(d.app.rescan);
    assert_eq!(d.app.count(Command::Rescan), 2);
}

#[test]
fn a_focused_text_input_keeps_its_keys() {
    let mut d = Driver::new(Editor::default());
    d.press(Shortcut::new('j'));
    d.press(Shortcut::command('a'));
    assert_eq!(
        (d.app.count(Command::Next), d.app.count(Command::SelectAll)),
        (1, 1)
    );
    d.click(d.app.input);
    d.press(Shortcut::new('j'));
    d.press(Shortcut::command('a'));
    d.press(Shortcut::command('s'));
    assert_eq!(
        (d.app.count(Command::Next), d.app.count(Command::SelectAll)),
        (1, 1),
        "characters and select-all go to the input"
    );
    assert_eq!(
        d.app.count(Command::Save),
        1,
        "the input does not handle ⌘S"
    );
}

#[test]
fn ui_shortcut_skips_keys_the_focused_widget_handles() {
    struct Probe {
        text: String,
        input: Rect,
        seen: u32,
    }
    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.seen += u32::from(ui.shortcut_pressed(Shortcut::command('a')));
            self.input = ui.text_input(&mut self.text).response().rect();
        }
    }
    let mut target = Offscreen::new(300.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Probe {
        text: String::new(),
        input: Rect::default(),
        seen: 0,
    };
    ctx.frame(&mut target, &mut app);
    ctx.input.shortcuts.push(Shortcut::command('a'));
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.seen, 1);
    let r = app.input;
    ctx.input.pointer = Some((r.x + 4.0, r.y + r.h / 2.0));
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut target, &mut app);
    (ctx.input.released, ctx.input.down) = (true, false);
    ctx.frame(&mut target, &mut app);
    ctx.input.shortcuts.push(Shortcut::command('a'));
    ctx.input.keys.push(Key::SelectAll);
    ctx.frame(&mut target, &mut app);
    assert_eq!(
        app.seen, 1,
        "select-all goes to the input while it has focus"
    );
}

#[test]
fn a_modal_dialog_keeps_keys_from_actions_outside_it() {
    let mut d = Driver::new(Editor {
        dialog: true,
        ..Editor::default()
    });
    d.frame();
    d.press(Shortcut::new('j'));
    d.press(Shortcut::command('s'));
    assert_eq!((d.app.in_dialog, d.app.count(Command::Next)), (1, 0));
    assert_eq!(d.app.count(Command::Save), 0);
}

#[test]
fn trigger_reports_the_action_within_the_same_frame() {
    let mut d = Driver::new(Editor::default());
    let passes = d.app.passes;
    d.app.palette = Some(Command::Save);
    d.frame();
    assert_eq!(d.app.count(Command::Save), 1);
    // The passes trigger, deliver to the app, and show its change.
    assert_eq!(d.app.passes, passes + 3);
    d.frame();
    assert_eq!(d.app.count(Command::Save), 1);
}

#[test]
fn key_for_gives_the_first_key_of_this_platform() {
    let d = Driver::new(Editor::default());
    assert_eq!(d.app.save_key, Some(Shortcut::command('s')));
    let keymap = Keymap::new().bind("cmd-,", Command::Save).bind("ctrl-alt-s", Command::Save);
    let first = keymap.keys(Command::Save).next();
    if cfg!(target_vendor = "apple") {
        assert_eq!(first, Shortcut::parse("cmd-,"));
    } else {
        assert_eq!(
            first,
            Shortcut::parse("ctrl-alt-s"),
            "other platforms have no Command"
        );
    }
}

#[test]
fn shortcuts_parse_and_show() {
    let minus = Shortcut::parse("mod--").unwrap();
    assert_eq!(minus, Shortcut::command('-'));
    let up = Shortcut::parse("Alt-Up").unwrap();
    assert_eq!(up.key, KeyCode::Named(Key::Up));
    assert_eq!(
        up.mods,
        Mods {
            alt: true,
            ..Mods::default()
        }
    );
    assert_eq!(Shortcut::parse("esc"), Shortcut::parse("escape"));
    for bad in ["", "mod-", "f13", "super-s", "mod-shift-enterr", " "] {
        assert_eq!(Shortcut::parse(bad), None, "{bad:?}");
    }
    let shown = Shortcut::parse("mod-shift-pageup").unwrap().to_string();
    if cfg!(target_vendor = "apple") {
        assert_eq!(shown, "⇧⌘⇞");
        assert_eq!(Shortcut::parse("ctrl-alt-f2").unwrap().to_string(), "⌃⌥F2");
    } else {
        assert_eq!(shown, "Ctrl+Shift+PageUp");
        assert_eq!(
            Shortcut::parse("ctrl-alt-f2").unwrap().to_string(),
            "Ctrl+Alt+F2"
        );
    }
}

#[test]
fn keymap_text_round_trips_and_reports_problems() {
    let defaults = Keymap::new()
        .bind("mod-s", Command::Save)
        .bind("f5", Command::Rescan)
        .bind("mod-r", Command::Rescan)
        .bind("mod-,", Command::Next);
    let text = defaults.to_text::<Command>();
    assert_eq!(
        text,
        "save = mod-s\nrescan = f5, mod-r\nselect-all =\nnext = mod-,\n"
    );
    let (same, problems) = Keymap::new().with_overrides::<Command>(&text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(same, defaults);

    let custom = "\
# 我的键位
save = mod-k
rescan =
next = mod-,, f6
select-all = mod-k
oops
open = mod-o
save = mod-s, mod-q, hyper-x
";
    let (keymap, problems) = defaults.with_overrides::<Command>(custom);
    let keys = |command| keymap.keys(command).collect::<Vec<_>>();
    assert_eq!(keys(Command::Rescan), []);
    assert_eq!(
        keys(Command::Next),
        [Shortcut::command(','), Shortcut::new(Key::F6)]
    );
    assert_eq!(keys(Command::SelectAll), [Shortcut::command('k')]);
    assert_eq!(
        keys(Command::Save),
        [Shortcut::command('s'), Shortcut::command('q')]
    );
    assert_eq!(
        problems,
        [
            KeymapProblem::Taken {
                line: 5,
                key: "mod-k".into(),
                other: "save"
            },
            KeymapProblem::Syntax { line: 6 },
            KeymapProblem::UnknownAction {
                line: 7,
                name: "open".into()
            },
            KeymapProblem::UnknownKey {
                line: 8,
                key: "hyper-x".into()
            },
        ]
    );
}

#[test]
fn a_later_binding_takes_the_key() {
    let keymap = Keymap::new().with_overrides::<Command>("save = f2\nnext = f2").0;
    assert_eq!(keymap.keys(Command::Save).count(), 0);
    assert_eq!(keymap.keys(Command::Next).count(), 1);
}

/// The change shows in the same frame as the click.
#[test]
fn state_changed_by_a_clicked_action_shows_in_the_same_frame() {
    struct Counter {
        saves: u32,
        shown: Vec<u32>,
        button: Rect,
    }
    impl App for Counter {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            // Declared before the action is handled, so another pass is needed.
            ui.text(self.saves);
            self.shown.push(self.saves);
            if ui.action(Command::Save) {
                self.saves += 1;
            }
            self.button = ui.button("Save").action(Command::Save).response().rect();
        }
    }
    let mut target = Offscreen::new(300.0, 100.0, 1.0).unwrap();
    // Hover motion would request redraws itself.
    let mut ctx = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut app = Counter {
        saves: 0,
        shown: Vec::new(),
        button: Rect::default(),
    };
    ctx.frame(&mut target, &mut app);
    let r = app.button;
    ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut target, &mut app);
    (ctx.input.released, ctx.input.down) = (true, false);
    app.shown.clear();
    let output = ctx.frame(&mut target, &mut app);
    assert_eq!(app.saves, 1);
    assert_eq!(
        app.shown.last(),
        Some(&1),
        "the last build pass shows the new value"
    );
    assert!(
        !output.repaint,
        "this frame is settled and needs no repaint"
    );
}

/// The comma separates, so the text reads back unchanged.
#[test]
fn a_minus_key_followed_by_more_keys_round_trips() {
    let defaults = Keymap::new()
        .bind("mod--", Command::Save)
        .bind("f3", Command::Save)
        .bind("-", Command::Next)
        .bind("f4", Command::Next);
    let text = defaults.to_text::<Command>();
    let (same, problems) = Keymap::new().with_overrides::<Command>(&text);
    assert!(problems.is_empty(), "{text}: {problems:?}");
    assert_eq!(same, defaults);
}

/// Reports the problem and keeps the old keys.
#[test]
fn a_line_of_unknown_keys_keeps_the_old_keys() {
    let defaults = Keymap::new().bind("mod-s", Command::Save);
    let (keymap, problems) = defaults.with_overrides::<Command>("save = hyper-x");
    assert_eq!(
        keymap.keys(Command::Save).collect::<Vec<_>>(),
        [Shortcut::command('s')]
    );
    assert!(matches!(
        problems[..],
        [KeymapProblem::UnknownKey { line: 1, .. }]
    ));
}

#[test]
fn a_byte_order_mark_is_ignored() {
    let (keymap, problems) = Keymap::new().with_overrides::<Command>("\u{feff}save = mod-k\n");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        keymap.keys(Command::Save).collect::<Vec<_>>(),
        [Shortcut::command('k')]
    );
}
