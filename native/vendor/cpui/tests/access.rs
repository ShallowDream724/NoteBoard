//! The accessibility tree and actions from assistive technology.

use cpui::accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, Toggled, TreeId};
use cpui::{App, Bitmap, Context, Key, Offscreen, Response, Style, Theme, Ui, Widget};

#[derive(Default)]
struct Form {
    name: String,
    agree: bool,
    clicks: u32,
    volume: f64,
    fruit: usize,
    tab: usize,
    dialog: bool,
    read_only: bool,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(300)).children(|ui| {
            ui.heading("设置");
            ui.text("说明文字");
            ui.text_input(&mut self.name)
                .placeholder("名字")
                .when(self.read_only, |input| input.read_only());
            self.clicks += u32::from(ui.button("提交").clicked());
            ui.checkbox(&mut self.agree, "同意条款");
            ui.slider(&mut self.volume, 0.0..=10.0).step(1.0);
            ui.select(&mut self.fruit, &[(0, "苹果"), (1, "香蕉")]);
            ui.tabs(&mut self.tab, &[(0, "一"), (1, "二")]);
            ui.progress(0.25);
            if self.dialog {
                ui.open_dialog("confirm");
            }
            ui.dialog("confirm").title("确认删除").children(|ui| {
                ui.text("删除后无法恢复");
            });
            self.dialog = ui.is_dialog_open("confirm");
        });
    }
}

#[test]
fn a_modal_blocks_background_typing_and_accessibility_and_restores_focus() {
    let mut d = Driver::new(Form {
        name: "original".into(),
        ..Form::default()
    });
    d.act(Role::TextInput, Action::Focus, None);
    let (field, _) = d.find(Role::TextInput);
    let (target_node, _) = d.find(Role::Button);
    d.app.dialog = true;
    d.frame();
    assert!(d.nodes().iter().all(|(id, _)| *id != field && *id != target_node));
    assert!(!d.ctx.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node,
        data: None,
    }));
    d.ctx.input.text.push_str("background");
    d.frame();
    assert_eq!(d.app.name, "original");
    assert_eq!(d.app.clicks, 0);

    // Stop sending the open request, then dismiss the dialog as a user would.
    d.app.dialog = false;
    d.ctx.input.keys.push(Key::Escape);
    d.frame();
    d.frame();
    assert_eq!(d.ctx.accessibility().focus, field);
}

struct Driver {
    r: Offscreen,
    ctx: Context,
    app: Form,
}

impl Driver {
    fn new(app: Form) -> Driver {
        let mut d = Driver {
            r: Offscreen::new(400.0, 500.0, 2.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app,
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.r, &mut self.app);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role) -> (NodeId, Node) {
        self.nodes()
            .into_iter()
            .find(|(_, n)| n.role() == role)
            .unwrap_or_else(|| panic!("no {role:?}"))
    }

    fn act(&mut self, role: Role, action: Action, data: Option<ActionData>) {
        let (target_node, _) = self.find(role);
        let request = ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data,
        };
        assert!(self.ctx.accessibility_action(request));
        self.frame();
        self.frame();
    }
}

#[test]
fn widgets_describe_their_role_name_and_state() {
    let d = Driver::new(Form {
        name: "张三".into(),
        agree: true,
        volume: 4.0,
        ..Form::default()
    });
    let update = d.ctx.accessibility();
    let root = update.tree.as_ref().unwrap().root;
    let (_, window) = update.nodes.iter().find(|(id, _)| *id == root).unwrap();
    assert_eq!(window.role(), Role::Window);
    assert!(!window.children().is_empty());

    assert_eq!(d.find(Role::Heading).1.label(), Some("设置"));
    assert_eq!(d.find(Role::Label).1.value(), Some("说明文字"));
    assert_eq!(d.find(Role::TextInput).1.value(), Some("张三"));
    assert_eq!(d.find(Role::Button).1.label(), Some("提交"));
    let check = d.find(Role::CheckBox).1;
    assert_eq!(
        (check.label(), check.toggled()),
        (Some("同意条款"), Some(Toggled::True))
    );
    let slider = d.find(Role::Slider).1;
    let range = (slider.min_numeric_value(), slider.max_numeric_value());
    assert_eq!(
        (slider.numeric_value(), range),
        (Some(4.0), (Some(0.0), Some(10.0)))
    );
    let combo = d.find(Role::ComboBox).1;
    assert_eq!(
        (combo.value(), combo.is_expanded()),
        (Some("苹果"), Some(false))
    );
    let tabs = d.find(Role::TabList).1;
    assert_eq!(tabs.children().len(), 2);
    assert_eq!(d.find(Role::Tab).1.is_selected(), Some(true));
    assert_eq!(
        d.find(Role::ProgressIndicator).1.numeric_value(),
        Some(0.25)
    );
    assert!(d.find(Role::Button).1.bounds().is_some_and(|b| b.x1 > b.x0));
}

#[test]
fn text_inside_a_widget_is_not_listed_twice() {
    let d = Driver::new(Form::default());
    let labels: Vec<_> = (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Label)
        .map(|(_, n)| n.value().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        labels,
        ["说明文字"],
        "the select expresses its own \"苹果\""
    );
}

/// Their inner text is not listed, or screen readers would read it twice.
#[test]
fn keys_and_alerts_are_read_once() {
    struct Page;
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.kbd("⌘K");
            ui.text("");
            ui.alert("已保存").title("完成");
        }
    }
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut target, &mut Page);
    let update = ctx.accessibility();
    let spoken: Vec<_> = (update.nodes.iter())
        .filter(|(_, n)| n.role() != Role::Window)
        .map(|(_, n)| (n.role(), n.label(), n.value()))
        .collect();
    assert_eq!(
        spoken,
        [
            (Role::Label, None, Some("⌘K")),
            (Role::Alert, Some("完成"), Some("已保存")),
        ]
    );
}

/// A widget in a field is named by it unless it has its own name.
#[test]
fn controls_are_named_by_their_aria_label() {
    #[derive(Default)]
    struct Page(f64, f64, usize, String);
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.slider(&mut self.0, 0.0..=10.0).aria_label("音量");
            ui.progress(0.5).aria_label("进度");
            ui.number_input(&mut self.1, 0.0..=9.0).aria_label("席位");
            ui.select(&mut self.2, &[(0, "苹果"), (1, "香蕉")]).aria_label("水果");
            ui.field("名字").children(|ui| {
                ui.text_input(&mut self.3).aria_label("全名");
            });
        }
    }
    let mut target = Offscreen::new(300.0, 400.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut target, &mut Page::default());
    let update = ctx.accessibility();
    let name = |role: Role| {
        let node = update.nodes.iter().find(|(_, n)| n.role() == role);
        node.and_then(|(_, n)| n.label().map(str::to_owned))
    };
    assert_eq!(name(Role::Slider).as_deref(), Some("音量"));
    assert_eq!(name(Role::ProgressIndicator).as_deref(), Some("进度"));
    assert_eq!(name(Role::SpinButton).as_deref(), Some("席位"));
    assert_eq!(name(Role::ComboBox).as_deref(), Some("水果"));
    assert_eq!(name(Role::TextInput).as_deref(), Some("全名"));
}

/// Images without `alt` are decorative and not listed.
#[test]
fn images_are_named_by_their_alt_text() {
    struct Page(Bitmap);
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.image(&self.0);
            ui.image(&self.0).alt("头像");
        }
    }
    let bitmap = Bitmap::from_rgba(4, 4, vec![0x80; 4 * 4 * 4]).unwrap();
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut target, &mut Page(bitmap));
    let update = ctx.accessibility();
    let images: Vec<_> = (update.nodes.iter())
        .filter(|(_, n)| n.role() == Role::Image)
        .map(|(_, n)| n.label())
        .collect();
    assert_eq!(images, [Some("头像")]);
}

#[test]
fn dialogs_are_modal_and_named_by_their_title() {
    let d = Driver::new(Form {
        dialog: true,
        ..Form::default()
    });
    let dialog = d.find(Role::Dialog).1;
    assert_eq!(
        (dialog.label(), dialog.is_modal()),
        (Some("确认删除"), true)
    );
    assert_eq!(dialog.children().len(), 2, "title and body");
}

#[test]
fn focus_follows_the_keyboard() {
    let mut d = Driver::new(Form::default());
    d.ctx.input.keys.push(Key::Tab);
    d.frame();
    d.frame();
    let (input, _) = d.find(Role::TextInput);
    assert_eq!(d.ctx.accessibility().focus, input);
}

#[test]
fn assistive_actions_click_set_values_and_step_sliders() {
    let mut d = Driver::new(Form::default());
    d.act(Role::Button, Action::Click, None);
    assert_eq!(d.app.clicks, 1);
    d.act(Role::CheckBox, Action::Click, None);
    assert!(d.app.agree);
    d.act(
        Role::TextInput,
        Action::SetValue,
        Some(ActionData::Value("李四".into())),
    );
    assert_eq!(d.app.name, "李四");
    d.act(Role::Slider, Action::Increment, None);
    d.act(Role::Slider, Action::Increment, None);
    assert_eq!(d.app.volume, 2.0);
    d.act(Role::Slider, Action::Decrement, None);
    assert_eq!(d.app.volume, 1.0);
    d.act(Role::Button, Action::Focus, None);
    let (button, _) = d.find(Role::Button);
    assert_eq!(d.ctx.accessibility().focus, button);
}

#[test]
fn trees_are_valid_for_the_platform_adapters() {
    // `accesskit_consumer`, used by platform adapters, fails on incomplete trees.
    let mut d = Driver::new(Form {
        dialog: true,
        ..Form::default()
    });
    let tree = accesskit_consumer::Tree::new(d.ctx.accessibility(), true);
    assert!(tree.state().root().children().count() > 0);
    d.app.dialog = false;
    d.ctx.input.keys.push(Key::Escape);
    d.frame();
    d.act(Role::ComboBox, Action::Click, None);
    assert_eq!(d.find(Role::ComboBox).1.is_expanded(), Some(true));
    assert_eq!(d.find(Role::ListBox).1.children().len(), 2);
    let tree = accesskit_consumer::Tree::new(d.ctx.accessibility(), true);
    assert!(tree.state().root().children().count() > 0);
}

#[test]
fn duplicate_keys_keep_the_tree_valid() {
    // Two items under one key share an id, and a screen reader is often the first to see it.
    struct Duplicates;
    impl App for Duplicates {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().gap(8).children(|ui| {
                for name in ["Ada", "Ada", "Grace"] {
                    ui.key(name, |ui| {
                        ui.button(name);
                        ui.text_input(&mut String::new()).placeholder(name);
                    });
                }
            });
        }
    }
    let mut r = Offscreen::new(300.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut r, &mut Duplicates);
    ctx.frame(&mut r, &mut Duplicates);
    let update = ctx.accessibility();
    let buttons = (update.nodes.iter()).filter(|(_, n)| n.role() == Role::Button);
    assert_eq!(buttons.count(), 2);
    let tree = accesskit_consumer::Tree::new(update, true);
    assert!(tree.state().root().children().count() > 0);
}

#[test]
fn focus_on_a_control_the_tree_leaves_out_falls_on_the_window() {
    // A widget described as a button speaks for what it contains, so the input is not listed.
    struct Card;
    impl Widget for Card {
        fn show(self, ui: &mut Ui<'_>) -> Response {
            let ((), response) = ui.container(Style::column().p(8)).children_with_response(|ui| {
                ui.text_input(&mut String::new()).placeholder("Name");
            });
            response
        }
    }
    struct Form;
    impl App for Form {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.add(Card).aria_role(Role::Button).aria_label("Card");
        }
    }
    let mut r = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut r, &mut Form);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut r, &mut Form);
    ctx.frame(&mut r, &mut Form);
    let update = ctx.accessibility();
    assert!(update.nodes.iter().all(|(_, n)| n.role() != Role::TextInput));
    assert_eq!(update.focus, update.tree.as_ref().unwrap().root);
    accesskit_consumer::Tree::new(update, true);
}

#[test]
fn read_only_inputs_only_advertise_and_accept_focus() {
    let mut d = Driver::new(Form {
        name: "original".into(),
        read_only: true,
        ..Form::default()
    });
    let (target_node, node) = d.find(Role::TextInput);
    assert!(node.supports_action(Action::Focus));
    assert!(!node.supports_action(Action::SetValue));
    let accepted = d.ctx.accessibility_action(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node,
        data: Some(ActionData::Value("replacement".into())),
    });
    assert!(!accepted);
    d.frame();
    assert_eq!(d.app.name, "original");
}
