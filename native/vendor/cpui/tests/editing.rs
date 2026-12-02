//! Input editing.

use std::time::{Duration, Instant};

use cpui::{App, Context, Key, Offscreen, Rect, Style, Theme, Ui};

#[derive(Default)]
struct Form {
    value: String,
    multiline: bool,
    password: bool,
    read_only: bool,
    max_length: Option<usize>,
    search: bool,
    input: Rect,
    changed: u32,
    submitted: u32,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w(320)).children(|ui| {
            let multiline = self.multiline;
            let input = ui.text_input(&mut self.value);
            let input = input.when(self.password, |i| i.password());
            let input = input.when(self.read_only, |i| i.read_only());
            let input = input.when_some(self.max_length, |i, n| i.max_length(n));
            let input = input.when(self.search, |i| i.icon(cpui::IconName::Search).clearable());
            let r = input.when(multiline, |i| i.multiline(3)).response();
            self.input = r.rect();
            self.changed += u32::from(r.changed());
            self.submitted += u32::from(r.submitted());
        });
    }
}

/// Presses are spaced too far apart to double-click unless asked.
struct Driver {
    r: Offscreen,
    ctx: Context,
    app: Form,
    start: Instant,
    ms: u64,
    clipboard: Option<String>,
}

impl Driver {
    fn new(value: &str, multiline: bool) -> Driver {
        let mut d = Driver {
            r: Offscreen::new(600.0, 400.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app: Form {
                value: value.into(),
                multiline,
                ..Form::default()
            },
            start: Instant::now(),
            ms: 0,
            clipboard: None,
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ms += 16;
        self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
        self.clipboard = self.ctx.frame(&mut self.r, &mut self.app).clipboard;
    }

    /// Waits `gap` milliseconds, then presses and releases at `at`.
    fn click_after(&mut self, at: (f32, f32), gap: u64) {
        self.ms += gap;
        self.ctx.input.pointer = Some(at);
        self.ctx.input.pressed = true;
        self.frame();
        self.ctx.input.released = true;
        self.frame();
    }

    fn click(&mut self, at: (f32, f32)) {
        self.click_after(at, 1000);
    }

    fn focus(&mut self) {
        let r = self.app.input;
        self.click((r.right() - 4.0, r.y + 12.0));
    }

    fn keys(&mut self, keys: &[Key]) {
        self.ctx.input.keys.extend_from_slice(keys);
        self.frame();
    }

    fn shift_keys(&mut self, keys: &[Key]) {
        self.ctx.input.shift = true;
        self.keys(keys);
        self.ctx.input.shift = false;
    }

    fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frame();
    }
}

#[test]
fn select_all_then_typing_replaces_everything() {
    let mut d = Driver::new("旧的内容", false);
    d.focus();
    d.keys(&[Key::SelectAll]);
    d.type_text("新");
    assert_eq!(d.app.value, "新");
    assert!(d.app.changed > 0);
}

#[test]
fn shift_arrows_select_and_words_move_by_word() {
    let mut d = Driver::new("hello big world", false);
    d.focus();
    // Select the last word and type over it.
    d.shift_keys(&[Key::WordLeft]);
    d.type_text("there");
    assert_eq!(d.app.value, "hello big there");
    // Selects the r.
    d.keys(&[Key::Left, Key::Left]);
    d.shift_keys(&[Key::Right]);
    d.keys(&[Key::Backspace]);
    assert_eq!(d.app.value, "hello big thee");
}

#[test]
fn copy_and_cut_fill_the_clipboard_and_paste_flattens_newlines() {
    let mut d = Driver::new("剪切这几个字", false);
    d.focus();
    d.shift_keys(&[Key::Left, Key::Left, Key::Left]);
    d.keys(&[Key::Copy]);
    assert_eq!(d.clipboard.as_deref(), Some("几个字"));
    assert_eq!(
        d.app.value, "剪切这几个字",
        "copying leaves the text unchanged"
    );
    d.keys(&[Key::Cut]);
    assert_eq!(d.clipboard.as_deref(), Some("几个字"));
    assert_eq!(d.app.value, "剪切这");
    // Without a selection, Copy and Cut do nothing.
    d.keys(&[Key::Copy, Key::Cut]);
    assert_eq!(d.clipboard, None);
    // Pasted newlines become spaces in a single-line input.
    d.type_text("第一行\n第二行");
    assert_eq!(d.app.value, "剪切这第一行 第二行");
}

#[test]
fn clicking_places_the_caret_and_double_click_selects_a_word() {
    let mut d = Driver::new("alpha beta", false);
    let r = d.app.input;
    d.click((r.x + 11.0, r.y + 12.0));
    d.type_text(">");
    assert_eq!(d.app.value, ">alpha beta");
    let at = (r.x + 10.0 + 60.0, r.y + 12.0);
    d.click(at);
    d.click_after(at, 100);
    d.type_text("gamma");
    assert_eq!(d.app.value, ">alpha gamma");
}

#[test]
fn long_text_scrolls_to_keep_the_caret_visible() {
    let mut d = Driver::new("", false);
    d.focus();
    d.type_text(&"很长的一行文字".repeat(10));
    d.frame();
    let ime = d.ctx.frame(&mut d.r, &mut d.app).ime_area.unwrap();
    let r = d.app.input;
    assert!(ime.x > r.x && ime.x < r.right(), "{ime:?} {r:?}");
    d.keys(&[Key::Home]);
    let ime = d.ctx.frame(&mut d.r, &mut d.app).ime_area.unwrap();
    assert!(ime.x < r.x + 20.0, "{ime:?}");
}

#[test]
fn multiline_inputs_insert_newlines_and_move_between_lines() {
    let mut d = Driver::new("", true);
    assert!(d.app.input.h > 60.0, "three lines tall: {:?}", d.app.input);
    d.focus();
    d.type_text("第一行");
    d.keys(&[Key::Enter]);
    d.type_text("第二行");
    assert_eq!(d.app.value, "第一行\n第二行");
    // The text lands near the end of the first line.
    d.keys(&[Key::Up]);
    d.keys(&[Key::End]);
    d.type_text("！");
    assert_eq!(d.app.value, "第一行！\n第二行");
    d.keys(&[Key::Down, Key::Home]);
    d.type_text("→");
    assert_eq!(d.app.value, "第一行！\n→第二行");
}

/// Lines kept from the last frame follow an edit that rewraps the paragraph above.
#[test]
fn moving_between_lines_follows_edits_that_rewrap() {
    let mut d = Driver::new("top\nbottom", true);
    d.focus();
    d.type_text(&" wrapped".repeat(30));
    d.keys(&[Key::Down; 12]);
    d.keys(&[Key::Home]);
    d.type_text("→");
    assert!(d.app.value.ends_with("\n→bottom"), "{:?}", d.app.value);
    d.keys(&[Key::Up; 12]);
    d.keys(&[Key::Home]);
    d.type_text("↑");
    assert!(d.app.value.starts_with("↑top wrapped"), "{:?}", d.app.value);
}

#[test]
fn dragging_selects_text() {
    let mut d = Driver::new("drag to select", false);
    let r = d.app.input;
    let y = r.y + 12.0;
    d.ctx.input.pointer = Some((r.x + 11.0, y));
    d.ctx.input.pressed = true;
    d.ctx.input.down = true;
    d.frame();
    // Dragging past the right edge selects to the end.
    d.ctx.input.pointer = Some((r.right() + 40.0, y));
    d.frame();
    d.ctx.input.released = true;
    d.ctx.input.down = false;
    d.frame();
    d.type_text("x");
    assert_eq!(d.app.value, "x");
}

#[test]
fn passwords_are_masked_and_cannot_be_copied() {
    use cpui::accesskit::Role;
    let mut d = Driver::new("密码ab", false);
    d.app.password = true;
    d.frame();
    let shown = |d: &Driver| {
        let nodes = d.ctx.accessibility().nodes;
        let input = nodes.iter().find(|(_, n)| n.role() == Role::PasswordInput);
        input.unwrap().1.value().unwrap().to_owned()
    };
    assert_eq!(
        shown(&d),
        "••••",
        "one dot per character, hidden from assistive technology too"
    );
    d.focus();
    d.type_text("c");
    assert_eq!(
        (d.app.value.as_str(), shown(&d).as_str()),
        ("密码abc", "•••••")
    );
    d.keys(&[Key::SelectAll]);
    d.keys(&[Key::Copy]);
    assert_eq!(d.clipboard, None);
    d.keys(&[Key::Cut]);
    assert_eq!(
        (d.clipboard.clone(), d.app.value.as_str()),
        (None, "密码abc")
    );
    // Arrows move by characters.
    d.keys(&[Key::End, Key::Left, Key::Left, Key::Left, Key::Backspace]);
    assert_eq!(d.app.value, "密abc");
    let r = d.app.input;
    d.click((r.x + 11.0, r.y + 12.0));
    d.type_text("<");
    d.click((r.right() - 4.0, r.y + 12.0));
    d.type_text(">");
    assert_eq!(d.app.value, "<密abc>");
    // A double click selects everything, not a word.
    d.app.value = "one two".into();
    d.frame();
    d.click((r.x + 14.0, r.y + 12.0));
    d.click_after((r.x + 14.0, r.y + 12.0), 100);
    d.type_text("x");
    assert_eq!(d.app.value, "x");
    d.app.value = "a".repeat(200);
    d.frame();
    assert_eq!(shown(&d).chars().count(), 200);
    d.keys(&[Key::End]);
    d.type_text("b");
    assert!(d.app.value.ends_with("ab") && d.app.value.len() == 201);
}

/// Focus, selection and copy work; nothing changes the text.
#[test]
fn read_only_inputs_can_be_copied_but_not_changed() {
    use cpui::accesskit::Role;
    let mut d = Driver::new("只读的内容", false);
    d.app.read_only = true;
    d.frame();
    let nodes = d.ctx.accessibility().nodes;
    let input = nodes.iter().find(|(_, n)| n.role() == Role::TextInput);
    assert!(input.unwrap().1.is_read_only());
    d.focus();
    d.type_text("新");
    d.keys(&[Key::Backspace, Key::Delete, Key::Enter]);
    d.keys(&[Key::SelectAll]);
    d.keys(&[Key::Cut]);
    assert_eq!((d.clipboard.clone(), d.app.changed), (None, 0));
    d.type_text("替换");
    assert_eq!(d.app.value, "只读的内容");
    d.keys(&[Key::Copy]);
    assert_eq!(d.clipboard.as_deref(), Some("只读的内容"));
}

#[test]
fn only_an_editable_input_asks_for_the_input_method() {
    use cpui::accesskit::Role;
    let mut d = Driver::new("ab", false);
    d.focus();
    let out = d.ctx.frame(&mut d.r, &mut d.app);
    assert!(
        out.ime && out.ime_area.is_some(),
        "an editable input enables the IME"
    );

    d.app.read_only = true;
    let out = d.ctx.frame(&mut d.r, &mut d.app);
    assert!(
        !out.ime && out.ime_area.is_none(),
        "a read-only input leaves the IME off"
    );
    let tree = d.ctx.accessibility();
    let input = tree.nodes.iter().find(|(_, n)| n.role() == Role::TextInput);
    assert_eq!(Some(tree.focus), input.map(|(id, _)| *id), "it keeps focus");
    // Let hover and focus transitions finish so only the preedit could change pixels.
    let settled = |d: &mut Driver| {
        (0..30).for_each(|_| d.frame());
        d.r.snapshot().pixels.clone()
    };
    let before = settled(&mut d);
    d.ctx.input.preedit = "nihao".into();
    assert_eq!(settled(&mut d), before, "composition does not show");
    d.app.read_only = false;
    let editable = settled(&mut d);
    d.ctx.input.preedit.clear();
    assert_ne!(settled(&mut d), editable, "but does in an editable input");
    d.app.read_only = true;
    d.keys(&[Key::SelectAll]);
    d.keys(&[Key::Copy]);
    assert_eq!(d.clipboard.as_deref(), Some("ab"), "it can still be copied");
}

/// The limit counts characters; replacing a selection frees room.
#[test]
fn max_length_stops_typing_and_pasting_at_the_limit() {
    let mut d = Driver::new("中文", false);
    d.app.max_length = Some(4);
    d.focus();
    d.type_text("abc");
    assert_eq!(d.app.value, "中文ab", "room for only two more characters");
    let changes = d.app.changed;
    d.type_text("x");
    assert_eq!((d.app.value.as_str(), d.app.changed), ("中文ab", changes));
    d.shift_keys(&[Key::Left, Key::Left]);
    d.type_text("xyz");
    assert_eq!(d.app.value, "中文xy");
    // Already overlong text stays; it only cannot grow.
    d.app.value = "已经超过四个字".into();
    d.frame();
    d.keys(&[Key::End]);
    d.type_text("!");
    assert_eq!(d.app.value, "已经超过四个字");
    d.keys(&[Key::Backspace]);
    assert_eq!(d.app.value, "已经超过四个");
}

/// Clicks land on the right character beside the icon. The clear button shows only with text,
/// empties it, reports a change and keeps focus.
#[test]
fn inputs_with_an_icon_can_be_cleared() {
    use cpui::accesskit::Role;
    let mut d = Driver::new("alpha beta", false);
    let plain = d.app.input;
    d.app.search = true;
    d.frame();
    d.frame();
    let r = d.app.input;
    assert!(
        r.x > plain.x + 10.0 && r.right() < plain.right() - 10.0,
        "both sides make room"
    );
    d.click((r.x + 1.0, r.y + 12.0));
    d.type_text(">");
    assert_eq!(d.app.value, ">alpha beta");
    // Clicking the icon also focuses.
    d.keys(&[Key::Escape]);
    d.click((plain.x + 12.0, r.y + 12.0));
    d.keys(&[Key::SelectAll]);
    d.type_text("abc");
    assert_eq!(d.app.value, "abc");

    let clear = |d: &Driver| {
        let nodes = d.ctx.accessibility().nodes;
        let found = (nodes.into_iter()).find(|(_, n)| n.role() == Role::Button);
        found.map(|(_, n)| {
            let b = n.bounds().unwrap();
            assert_eq!(n.label(), Some("Clear"));
            (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
        })
    };
    let changes = d.app.changed;
    let at = clear(&d).expect("clear button shown when there is text");
    d.click(at);
    assert_eq!(d.app.value, "");
    assert_eq!(d.app.changed, changes + 1);
    assert!(clear(&d).is_none(), "clear button disappears once empty");
    d.type_text("x");
    assert_eq!(d.app.value, "x", "focus stays in the input");
}

/// The column of the accent caret along the input's middle line, borders excluded.
fn caret_column(d: &mut Driver) -> usize {
    d.frame();
    let image = d.r.snapshot();
    let accent = {
        let c = Theme::light().accent;
        let channel = |v: f32| (v * 255.0).round() as u32;
        (channel(c.r) << 16) | (channel(c.g) << 8) | channel(c.b)
    };
    let r = d.app.input;
    let y = (r.y + r.h / 2.0) as usize;
    let row = &image.pixels[y * image.width as usize..][..image.width as usize];
    let (from, to) = ((r.x + 4.0) as usize, (r.right() - 4.0) as usize);
    (from..to).find(|&x| row[x] & 0x00ff_ffff == accent).expect("caret not found")
}

/// Without a position, or one off a character boundary, the caret is at the end.
#[test]
fn the_caret_follows_the_input_method_inside_the_composition() {
    let mut d = Driver::new("ab", false);
    d.focus();
    d.keys(&[Key::End]);
    let plain = caret_column(&mut d);
    d.ctx.input.preedit = "nihao".into();
    let end = caret_column(&mut d);
    assert!(
        end > plain,
        "preedit text sits at the caret, with the caret after it"
    );
    d.ctx.input.preedit_cursor = Some((2, 2));
    let middle = caret_column(&mut d);
    d.ctx.input.preedit_cursor = Some((0, 0));
    let start = caret_column(&mut d);
    assert!(start < middle && middle < end, "{start} {middle} {end}");
    assert_eq!(
        start, plain,
        "at the start of the preedit it matches the original caret"
    );
    // A segment being converted: the caret is at its end.
    d.ctx.input.preedit_cursor = Some((0, 2));
    assert_eq!(caret_column(&mut d), middle);
    d.ctx.input.preedit = "你好".into();
    d.ctx.input.preedit_cursor = None;
    let end = caret_column(&mut d);
    for invalid in [(1, 1), (0, 4), (9, 9), (3, 0)] {
        d.ctx.input.preedit_cursor = Some(invalid);
        assert_eq!(caret_column(&mut d), end, "{invalid:?}");
    }
    d.ctx.input.preedit_cursor = Some((3, 3));
    assert!(caret_column(&mut d) < end);
}

#[test]
fn enter_does_not_submit_a_multiline_input_that_cannot_take_a_newline() {
    for (read_only, max_length) in [(true, None), (false, Some(2))] {
        let mut d = Driver::new("ab", true);
        (d.app.read_only, d.app.max_length) = (read_only, max_length);
        d.focus();
        d.keys(&[Key::End, Key::Enter]);
        assert_eq!(d.app.value, "ab");
        assert_eq!(
            d.app.submitted, 0,
            "read_only {read_only}, max_length {max_length:?}"
        );
    }
    // A single line still submits, read-only included.
    let mut d = Driver::new("ab", false);
    d.app.read_only = true;
    d.focus();
    d.keys(&[Key::Enter]);
    assert_eq!(d.app.submitted, 1);
}

/// Sets the focused input's value the way assistive technology does.
fn set_by_assistive_technology(d: &mut Driver, text: &str) {
    use cpui::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
    let nodes = d.ctx.accessibility().nodes;
    let target = (nodes.iter())
        .find(|(_, n)| matches!(n.role(), Role::TextInput | Role::MultilineTextInput))
        .unwrap()
        .0;
    assert!(d.ctx.accessibility_action(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: target,
        data: Some(ActionData::Value(text.into())),
    }));
    d.frame();
}

#[test]
fn a_value_set_by_assistive_technology_obeys_the_input_limits() {
    let mut d = Driver::new("", false);
    d.app.max_length = Some(5);
    d.frame();
    set_by_assistive_technology(&mut d, "a\r\nb\ncdefg");
    assert_eq!(d.app.value, "a b c");
    assert_eq!(d.app.changed, 1);
    // The same value again is not a change.
    set_by_assistive_technology(&mut d, "a b c");
    assert_eq!(d.app.changed, 1);

    let mut d = Driver::new("", true);
    set_by_assistive_technology(&mut d, "a\r\nb");
    assert_eq!(d.app.value, "a\nb");
}
