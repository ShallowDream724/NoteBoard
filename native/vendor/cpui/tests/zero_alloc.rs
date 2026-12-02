//! A settled frame allocates nothing.

#![allow(unsafe_code)] // The counting global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use cpui::{
    App, Color, Context, CustomOptions, Frame, Keymap, Offscreen, Rect, Shortcut, Sizing, Style,
    Theme, Ui,
};

cpui::actions! {
    enum Command {
        Save = "save",
        Rescan = "rescan",
    }
}

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: forwards to the system allocator, only counting on this thread.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller upholds the `GlobalAlloc::alloc` contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator (the system one) with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: the caller upholds the `GlobalAlloc::realloc` contract.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// `CPUI_ALLOC_TRACE` prints a backtrace for each counted allocation.
fn count() {
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
            on.set(false);
            if std::env::var_os("CPUI_ALLOC_TRACE").is_some() {
                let bt = std::backtrace::Backtrace::force_capture().to_string();
                let ours: Vec<&str> = bt.lines().filter(|l| l.contains("cpui")).take(8).collect();
                eprintln!("ALLOC\n{}", ours.join("\n"));
            }
            on.set(true);
        }
    });
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Default)]
struct Everything {
    count: u32,
    agree: bool,
    name: String,
    input: Rect,
    frames: u64,
    /// Not displayed: changed text would need shaping again.
    saved: u32,
    selected: Option<u32>,
    sort: Option<cpui::Sort>,
    city: usize,
}

const CITIES: [(usize, &str); 4] = [(0, "北京"), (1, "Berlin"), (2, "Lisbon"), (3, "Oslo")];

impl App for Everything {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.frames += 1;
        if self.frames == 1 {
            ui.toast("已保存").description("所有更改都已写入磁盘。").persistent();
        }
        ui.set_action_enabled(Command::Rescan, self.saved > 0);
        if ui.action(Command::Save) {
            self.saved += 1;
        }
        let muted = ui.theme().muted_foreground;
        ui.menu_bar().children(|ui| {
            ui.menu("文件").children(|ui| {
                ui.menu_item("保存").action(Command::Save);
            });
            ui.menu("帮助").children(|ui| {
                ui.menu_item("关于");
            });
        });
        ui.row().w_fill().h(100).gap(8).children(|ui| {
            ui.column().w(200).children(|ui| {
                ui.tree(&mut self.selected).children(|tree| {
                    tree.item(1, "src").default_open(true).children(|tree| {
                        tree.item(2, "main.rs").show();
                        tree.item(3, "lib.rs").show();
                    });
                    tree.item(4, "README.md").show();
                });
            });
            let columns = [
                cpui::TableColumn::new("名称").sortable(),
                cpui::TableColumn::new("大小").w(80).sortable(),
            ];
            let table = ui.table(&columns, 50).h(100).sort(&mut self.sort);
            table.show(|row, i| {
                row.text(format_args!("文件 {i}"));
                row.text(i * 3);
            });
        });
        ui.container(Style::column().p(16.0).gap(10.0).w_fill()).children(|ui| {
            ui.heading("你好，CPUI");
            // Punctuation fonts decided from the text around them.
            ui.text("他说“你好”。");
            ui.text("中文——English “引用”");
            ui.text(format_args!("点了 {} 次", self.count)).text_color(muted);
            ui.row().gap(8).children(|ui| {
                if ui.button(format_args!("点击 {}", self.count)).clicked() {
                    self.count += 1;
                }
                ui.checkbox(&mut self.agree, "同意");
                ui.icon(cpui::IconName::Folder);
                let refresh = ui.button("刷新").icon(cpui::IconName::Refresh);
                refresh.icon_only().tooltip("刷新");
                ui.button("保存").action(Command::Save);
                ui.button("重新扫描").action(Command::Rescan);
                ui.spacer();
            });
            let t = ui.theme();
            let opened = ui.local("opened", || 0u32);
            ui.local_mut("opened", || 0u32, |n| *n = opened);
            let card = ui.row().p(8).rounded_md().hover(|s| s.bg(t.muted));
            card.focus_within(|s| s.ring(3, t.ring)).children(|ui| {
                ui.text("悬停时变色");
            });
            ui.text("مرحبا بالعالم 2026، English").w_fill().selectable();
            self.input = ui.text_input(&mut self.name).placeholder("输入文字").response().rect();
            ui.combobox(&mut self.city, &CITIES).placeholder("城市");
        });
        ui.scroll().style(Style::column().w_fill().h(120.0)).children(|ui| {
            for i in 0..20 {
                ui.text(format_args!("滚动区域第 {i} 行"));
            }
        });
        ui.list(1000).row_height(24.0).style(Style::column().fill()).show(|ui, i| {
            ui.button(format_args!("第 {i} 行"));
        });
        ui.custom(
            7,
            Sizing::Fixed(200.0),
            Sizing::Fixed(80.0),
            CustomOptions::new().opaque(),
        );
    }

    fn paint(&mut self, _key: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, Color::hex(0x202020));
        frame.rounded(
            Rect::new(rect.x + 10.0, rect.y + 10.0, 50.0, 30.0),
            4.0,
            Color::hex(0x3080ff),
        );
    }
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn steady_frames_do_not_allocate() {
    let mut renderer = Offscreen::new(800.0, 600.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.set_keymap(Keymap::new().bind("mod-s", Command::Save).bind("f5", Command::Rescan));
    let mut app = Everything {
        name: "已有内容 שלום".into(),
        selected: Some(2),
        sort: Some(cpui::Sort::descending(1)),
        ..Everything::default()
    };

    for _ in 0..3 {
        ctx.frame(&mut renderer, &mut app);
    }
    ctx.input.pointer = Some(center(app.input));
    ctx.input.pressed = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.released = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.pointer = Some((400.0, 500.0));
    ctx.input.scroll = 2400.0;
    ctx.input.shortcuts.push(Shortcut::command('s'));
    for _ in 0..5 {
        ctx.frame(&mut renderer, &mut app);
    }

    // Check that the counter counts.
    COUNTING.with(|on| on.set(true));
    std::hint::black_box(Box::new(1u64));
    COUNTING.with(|on| on.set(false));
    assert_eq!(ALLOCATIONS.with(Cell::get), 1);
    ALLOCATIONS.with(|n| n.set(0));

    let points = [
        center(app.input),
        (400.0, 500.0),
        (60.0, 90.0),
        (10.0, 10.0),
    ];
    let mut outputs = Vec::with_capacity(16);
    COUNTING.with(|on| on.set(true));
    for i in 0..16 {
        ctx.input.pointer = Some(points[i % points.len()]);
        if i % 4 == 0 {
            ctx.input.shortcuts.push(Shortcut::command('s'));
        }
        outputs.push(ctx.frame(&mut renderer, &mut app));
    }
    COUNTING.with(|on| on.set(false));

    let allocations = ALLOCATIONS.with(Cell::get);
    assert!(
        outputs.iter().all(|o| o.drawn),
        "offscreen drawing always completes"
    );
    assert!(outputs.iter().all(|o| o.ime), "the input should keep focus");
    assert_eq!(app.saved, 5, "each ⌘S saves once");
    assert_eq!(
        allocations, 0,
        "{allocations} allocations in 16 frames after settling"
    );
}

/// A combobox with its list open on a typed query.
#[derive(Default)]
struct Searching {
    city: usize,
    field: Rect,
}

impl App for Searching {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(16.0)).children(|ui| {
            let combobox = ui.combobox(&mut self.city, &CITIES).w(200);
            self.field = combobox.response().rect();
        });
    }
}

#[test]
fn an_open_combobox_filtering_by_a_query_does_not_allocate() {
    let mut renderer = Offscreen::new(400.0, 300.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Searching::default();
    ctx.frame(&mut renderer, &mut app);
    ctx.input.pointer = Some(center(app.field));
    ctx.input.pressed = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.released = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.text.push_str("li");
    for _ in 0..5 {
        ctx.frame(&mut renderer, &mut app);
    }
    let list = |ctx: &Context| {
        let nodes = ctx.accessibility().nodes;
        let options =
            nodes.iter().filter(|(_, n)| n.role() == cpui::accesskit::Role::ListBoxOption);
        options.filter_map(|(_, n)| n.label().map(str::to_owned)).collect::<Vec<_>>()
    };
    assert_eq!(list(&ctx), ["Berlin", "Lisbon"], "open and filtered");

    // Over the options, and off the list.
    let below = app.field.bottom();
    let points = [(60.0, below + 20.0), (60.0, below + 50.0), (380.0, 280.0)];
    ALLOCATIONS.with(|n| n.set(0));
    COUNTING.with(|on| on.set(true));
    for i in 0..12 {
        ctx.input.pointer = Some(points[i % points.len()]);
        ctx.frame(&mut renderer, &mut app);
    }
    COUNTING.with(|on| on.set(false));
    let allocations = ALLOCATIONS.with(Cell::get);
    assert_eq!(list(&ctx).len(), 2, "still open");
    assert_eq!(
        allocations, 0,
        "{allocations} allocations in 12 frames after settling"
    );
}

/// Translated text in every frame.
#[cfg(feature = "i18n")]
struct Translated;

#[cfg(feature = "i18n")]
impl App for Translated {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(16.0).gap(8.0)).children(|ui| {
            ui.heading(cpui::t!("title"));
            ui.button(cpui::t!("save")).tooltip(cpui::t!("save.tooltip"));
        });
    }
}

#[cfg(feature = "i18n")]
#[test]
fn translated_text_does_not_allocate() {
    cpui::i18n::Translations::new()
        .add(
            "en-US",
            "title = Notes\nsave = Save\n    .tooltip = Save the note",
        )
        .install();
    let mut renderer = Offscreen::new(400.0, 300.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Translated;
    let points = [(30.0, 30.0), (200.0, 200.0), (40.0, 70.0)];
    for point in points {
        ctx.input.pointer = Some(point);
        ctx.frame(&mut renderer, &mut app);
    }
    ALLOCATIONS.with(|n| n.set(0));
    COUNTING.with(|on| on.set(true));
    for i in 0..12 {
        ctx.input.pointer = Some(points[i % points.len()]);
        ctx.frame(&mut renderer, &mut app);
    }
    COUNTING.with(|on| on.set(false));
    let allocations = ALLOCATIONS.with(Cell::get);
    assert_eq!(allocations, 0, "{allocations} allocations in 12 frames");
}
