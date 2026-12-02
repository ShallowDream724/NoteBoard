//! Form fields and required marks.

use cpui::accesskit::Role;
use cpui::{App, Context, Offscreen, Theme, Ui};

#[derive(Default)]
struct Signup {
    name: String,
    note: String,
}

impl App for Signup {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.form().children(|ui| {
            ui.field("名字").required().children(|ui| {
                ui.text_input(&mut self.name);
            });
            ui.field("备注").children(|ui| {
                ui.text_input(&mut self.note);
            });
        });
    }
}

#[test]
fn required_fields_mark_their_control() {
    let mut target = Offscreen::new(400.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Signup::default();
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    let tree = ctx.accessibility();
    let inputs: Vec<_> = (tree.nodes.iter())
        .filter(|(_, n)| n.role() == Role::TextInput)
        .map(|(_, n)| (n.label().unwrap_or_default().to_owned(), n.is_required()))
        .collect();
    assert_eq!(inputs, [("名字".into(), true), ("备注".into(), false)]);
    let star = (tree.nodes.iter()).any(|(_, n)| n.value() == Some("*") || n.label() == Some("*"));
    assert!(!star, "the asterisk is not read out on its own");
}

#[derive(Default)]
struct Checked {
    email: String,
    name: String,
    code: String,
}

impl App for Checked {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.field("Email").error("Enter an email address.").children(|ui| {
            ui.text_input(&mut self.email);
        });
        ui.field("Name").children(|ui| {
            ui.text_input(&mut self.name);
        });
        let field = ui.field("Code").error("Enter six digits.").error_frame(false);
        field.children(|ui| {
            ui.text_input(&mut self.code);
        });
    }
}

#[test]
fn an_error_shows_on_its_control_only() {
    let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
    let theme = Theme::light();
    let mut ctx = Context::new(theme);
    let mut app = Checked::default();
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    let tree = ctx.accessibility();
    let image = target.snapshot();
    let borders: Vec<_> = (tree.nodes.iter())
        .filter(|(_, n)| n.role() == Role::TextInput)
        .map(|(_, n)| {
            let b = n.bounds().unwrap();
            let (x, y) = (b.x0.round() as u32, ((b.y0 + b.y1) / 2.0) as u32);
            image.pixels[(y * image.width + x) as usize] & 0x00ff_ffff
        })
        .collect();
    let danger = 0xdc2626;
    assert_eq!(borders.len(), 3);
    assert_eq!(
        borders[0], danger,
        "the field with an error frames its control in red"
    );
    assert_ne!(borders[1], danger, "the next field is not affected");
    assert_ne!(borders[2], danger, "the frame can be turned off");
}
