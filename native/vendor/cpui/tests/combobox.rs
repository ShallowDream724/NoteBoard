//! Comboboxes: typing in the field filters the options, for one value or several.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

const FRUITS: [(u8, &str); 5] = [
    (1, "Apple"),
    (2, "Apricot"),
    (3, "Banana"),
    (4, "Cherry"),
    (5, "Grape"),
];

#[derive(Default)]
struct Page {
    fruit: u8,
    changes: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // The button above keeps the list below the combobox.
        ui.button("Other");
        let combobox = ui.combobox(&mut self.fruit, &FRUITS).placeholder("Pick");
        self.changes += u32::from(combobox.w(200).changed());
    }
}

fn options(d: &Driver<Page>) -> Vec<String> {
    (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::ListBoxOption)
        .map(|(_, n)| n.label().unwrap().to_owned())
        .collect()
}

fn open(d: &mut Driver<Page>) {
    let trigger = d.first(Role::ComboBox);
    d.click_node(&trigger);
    d.frame();
}

#[test]
fn it_shows_the_placeholder_until_a_value_matches() {
    let mut d = Driver::new(Page::default());
    let node = d.first(Role::ComboBox);
    assert_eq!((node.value(), node.placeholder()), (None, Some("Pick")));
    assert_eq!(node.is_expanded(), Some(false));
    d.app.fruit = 3;
    d.frame();
    assert_eq!(d.first(Role::ComboBox).value(), Some("Banana"));
}

#[test]
fn typing_filters_the_options_ignoring_case() {
    let mut d = Driver::new(Page::default());
    open(&mut d);
    assert_eq!(d.first(Role::ComboBox).is_expanded(), Some(true));
    assert_eq!(options(&d).len(), 5);
    d.type_text("AP");
    d.frame();
    assert_eq!(options(&d), ["Apple", "Apricot", "Grape"]);
    d.type_text("r");
    d.frame();
    assert_eq!(options(&d), ["Apricot"]);
    d.type_text("zz");
    d.frame();
    assert!(options(&d).is_empty());
    let texts: Vec<_> = (d.nodes().into_iter())
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect();
    assert!(texts.iter().any(|t| t == "No results"), "{texts:?}");
    assert_eq!(
        (d.app.fruit, d.app.changes),
        (0, 0),
        "filtering does not change the value"
    );
}

#[test]
fn arrows_move_through_the_matches_and_enter_chooses() {
    let mut d = Driver::new(Page::default());
    open(&mut d);
    d.type_text("a");
    d.frame();
    assert_eq!(options(&d), ["Apple", "Apricot", "Banana", "Grape"]);
    d.key(Key::Down);
    d.key(Key::Down);
    d.key(Key::Up);
    d.key(Key::Enter);
    assert_eq!((d.app.fruit, d.app.changes), (2, 1));
    let node = d.first(Role::ComboBox);
    assert_eq!(
        (node.value(), node.is_expanded()),
        (Some("Apricot"), Some(false))
    );
    assert!(options(&d).is_empty(), "the list closes after a selection");
    // Focus stays: an arrow shows every option again, with the current one highlighted.
    d.key(Key::Down);
    d.frame();
    assert_eq!(options(&d).len(), 5);
    assert_eq!(d.app.fruit, 2, "the arrow that opens it does not move");
    d.key(Key::Down);
    d.key(Key::Enter);
    assert_eq!(d.app.fruit, 3);
}

#[test]
fn clicking_an_option_chooses_it() {
    let mut d = Driver::new(Page::default());
    open(&mut d);
    d.click(Role::ListBoxOption, "Cherry");
    d.frame();
    assert_eq!((d.app.fruit, d.app.changes), (4, 1));
    open(&mut d);
    let selected: Vec<_> = (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::ListBoxOption && n.is_selected() == Some(true))
        .map(|(_, n)| n.label().unwrap().to_owned())
        .collect();
    assert_eq!(selected, ["Cherry"]);
    // Choosing the same option is not a change.
    d.click(Role::ListBoxOption, "Cherry");
    d.frame();
    assert_eq!(d.app.changes, 1);
}

#[test]
fn escape_and_a_press_outside_close_it_without_choosing() {
    let mut d = Driver::new(Page::default());
    open(&mut d);
    d.type_text("ban");
    d.key(Key::Escape);
    d.frame();
    assert!(options(&d).is_empty());
    assert_eq!(d.app.fruit, 0);
    open(&mut d);
    assert_eq!(options(&d).len(), 5);
    d.click(Role::Button, "Other");
    d.frame();
    assert!(options(&d).is_empty());
    assert_eq!((d.app.fruit, d.app.changes), (0, 0));
}

#[test]
fn typing_in_the_closed_field_opens_the_list() {
    let mut d = Driver::new(Page::default());
    d.key(Key::Tab);
    d.key(Key::Tab);
    assert_eq!(d.first(Role::ComboBox).is_expanded(), Some(false));
    d.type_text("ch");
    d.frame();
    assert_eq!(options(&d), ["Cherry"]);
    d.key(Key::Enter);
    assert_eq!(d.app.fruit, 4);
    assert_eq!(d.first(Role::ComboBox).value(), Some("Cherry"));
}

#[test]
fn closing_without_choosing_puts_the_chosen_option_back() {
    let mut d = Driver::new(Page {
        fruit: 3,
        ..Page::default()
    });
    open(&mut d);
    // The chosen text is selected, so typing replaces it; every option shows until then.
    assert_eq!(options(&d).len(), 5);
    d.type_text("gr");
    d.frame();
    assert_eq!(d.first(Role::ComboBox).value(), Some("gr"));
    d.key(Key::Escape);
    d.frame();
    assert_eq!(d.first(Role::ComboBox).value(), Some("Banana"));
    assert_eq!((d.app.fruit, d.app.changes), (3, 0));
}

#[derive(Default)]
struct Many {
    fruits: Vec<u8>,
    changes: u32,
}

impl App for Many {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        let combobox = ui.multi_combobox(&mut self.fruits, &FRUITS).placeholder("Pick");
        self.changes += u32::from(combobox.changed());
    }
}

#[test]
fn several_options_are_chosen_and_removed() {
    let mut d = Driver::new(Many::default());
    let field = d.first(Role::ComboBox);
    assert_eq!(field.placeholder(), Some("Pick"));
    d.click_node(&field);
    d.frame();
    d.click(Role::ListBoxOption, "Banana");
    d.frame();
    // The list stays open for the next one.
    d.click(Role::ListBoxOption, "Apple");
    d.frame();
    assert_eq!((d.app.fruits.clone(), d.app.changes), (vec![3, 1], 2));
    assert_eq!(d.first(Role::ComboBox).is_expanded(), Some(true));
    // Typing filters, Enter chooses, and the text is cleared for the next search.
    d.type_text("gr");
    d.frame();
    d.key(Key::Enter);
    d.frame();
    assert_eq!(d.app.fruits, [3, 1, 5]);
    assert_eq!(d.first(Role::ComboBox).value(), None);
    // Choosing a chosen option removes it.
    d.click(Role::ListBoxOption, "Apple");
    d.frame();
    assert_eq!(d.app.fruits, [3, 5]);
    // Backspace in the empty field removes the last one.
    d.key(Key::Backspace);
    assert_eq!(d.app.fruits, [3]);
    // Each chosen option has a button that removes it.
    let remove = (d.nodes().into_iter())
        .find(|(_, n)| n.role() == Role::Button && n.description() == Some("Banana"));
    let remove = remove.expect("a button to remove Banana").1;
    d.click_node(&remove);
    d.frame();
    assert!(d.app.fruits.is_empty());
    assert_eq!(d.app.changes, 6);
}

/// A combobox of a thousand options.
struct Thousand {
    value: usize,
    options: Vec<(usize, String)>,
}

impl App for Thousand {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        ui.combobox(&mut self.value, &self.options).w(200);
    }
}

#[test]
fn a_long_list_builds_the_options_near_view_and_follows_the_keyboard() {
    let options = (0..1000).map(|i| (i, format!("Option {i}"))).collect();
    let mut d = Driver::new(Thousand { value: 0, options });
    let trigger = d.first(Role::ComboBox);
    d.click_node(&trigger);
    d.frame();
    let built = |d: &Driver<Thousand>| {
        let nodes = d.nodes().into_iter();
        nodes.filter(|(_, n)| n.role() == Role::ListBoxOption).count()
    };
    assert!(built(&d) < 60, "built {} options", built(&d));
    for _ in 0..100 {
        d.key(Key::Down);
    }
    assert!(built(&d) < 60);
    d.key(Key::Enter);
    assert_eq!(d.app.value, 100);
}
