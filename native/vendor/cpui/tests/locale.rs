//! Built-in text: English by default, replaceable by preset or entry.

use cpui::accesskit::Role;
use cpui::{App, Context, Locale, Offscreen, Theme, Ui};

struct Confirm {
    locale: Option<Locale>,
}

impl App for Confirm {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(locale) = self.locale.take() {
            ui.set_locale(locale);
        }
        ui.open_dialog("discard");
        let _ = ui.alert_dialog("discard", "Discard?").confirmed();
    }
}

fn buttons(ctx: &Context) -> Vec<String> {
    let nodes = ctx.accessibility().nodes;
    let mut labels: Vec<String> = nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect();
    labels.sort();
    labels
}

#[test]
fn alert_dialog_buttons_follow_the_locale() {
    let mut r = Offscreen::new(500.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Confirm { locale: None };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(buttons(&ctx), ["Cancel", "OK"]);
    app.locale = Some(Locale::zh_cn());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(buttons(&ctx), ["取消", "确定"]);
    assert_eq!(ctx.locale(), Locale::zh_cn());
}

#[test]
fn single_texts_can_be_replaced() {
    let mut locale = Locale::zh_cn();
    locale.ok = "好";
    let mut r = Offscreen::new(500.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.set_locale(locale);
    let mut app = Confirm { locale: None };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(buttons(&ctx), ["取消", "好"]);
}

struct Saved;

impl App for Saved {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.toast("已保存").persistent();
    }
}

#[test]
fn the_toast_close_button_is_named_by_the_locale() {
    let mut r = Offscreen::new(500.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut r, &mut Saved);
    assert_eq!(buttons(&ctx), ["Close"]);
    ctx.set_locale(Locale::zh_cn());
    ctx.frame(&mut r, &mut Saved);
    assert_eq!(buttons(&ctx), ["关闭"]);
}

#[test]
fn language_tags_choose_a_built_in_locale() {
    let cases = [
        ("en", Some(Locale::en())),
        ("en-GB", Some(Locale::en())),
        ("zh", Some(Locale::zh_cn())),
        ("zh-CN", Some(Locale::zh_cn())),
        ("zh-Hans-HK", Some(Locale::zh_cn())),
        ("zh-Hant", Some(Locale::zh_tw())),
        ("zh-TW", Some(Locale::zh_tw())),
        ("zh_HK.UTF-8", Some(Locale::zh_tw())),
        ("ja-JP", Some(Locale::ja())),
        ("KO-kr", Some(Locale::ko())),
        ("fr-FR", None),
        ("", None),
    ];
    for (tag, locale) in cases {
        assert_eq!(Locale::for_language(tag), locale, "{tag}");
    }
}

#[test]
fn every_built_in_locale_is_complete() {
    for locale in [
        Locale::en(),
        Locale::zh_cn(),
        Locale::zh_tw(),
        Locale::ja(),
        Locale::ko(),
    ] {
        let texts = [
            locale.ok,
            locale.cancel,
            locale.cut,
            locale.copy,
            locale.paste,
            locale.select_all,
            locale.decrease,
            locale.increase,
            locale.clear,
            locale.close,
            locale.show_password,
            locale.hide_password,
            locale.search,
            locale.no_results,
            locale.previous_month,
            locale.next_month,
            locale.pick_date,
            locale.pick_date_range,
            locale.saturation_brightness,
            locale.hue,
            locale.opacity,
        ];
        assert!(texts.iter().all(|t| !t.is_empty()), "{locale:?}");
        assert!(locale.months.iter().chain(&locale.weekdays).all(|t| !t.is_empty()));
        assert!(
            locale.month_heading.contains("{month}") && locale.month_heading.contains("{year}")
        );
    }
    // The system's choice is always one of them.
    let system = Locale::system();
    assert!(
        [
            Locale::en(),
            Locale::zh_cn(),
            Locale::zh_tw(),
            Locale::ja(),
            Locale::ko()
        ]
        .contains(&system)
    );
}
