use std::sync::{OnceLock, mpsc};

use cpui::{IconName, Key, Ui};
use cpui_render::FontFamily;
use noteboard_settings::{FontSelectionSource, TypographySettings};

mod preview;

const PREVIEW_HEIGHT: f32 = 44.;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Category {
    All,
    Chinese,
    #[default]
    Western,
    Monospace,
}

impl Category {
    const CHOICES: [(Self, &'static str); 4] = [
        (Self::All, "全部"),
        (Self::Chinese, "中文"),
        (Self::Western, "西文"),
        (Self::Monospace, "等宽"),
    ];

    fn matches(self, font: &Family) -> bool {
        match self {
            Self::All => true,
            Self::Chinese => font.chinese,
            Self::Western => font.western && !font.chinese,
            Self::Monospace => font.monospaced,
        }
    }
}

struct Family {
    name: &'static str,
    display: String,
    searchable: String,
    chinese: bool,
    western: bool,
    monospaced: bool,
}

#[derive(Default)]
pub(super) struct Picker {
    catalog: Option<&'static [Family]>,
    loading: Option<mpsc::Receiver<&'static [Family]>>,
    category: Category,
    query: String,
    cursor: Option<usize>,
    pointer: Option<(f32, f32)>,
    preview: preview::Preview,
    showing: bool,
}

impl Picker {
    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, typography: &mut TypographySettings) {
        // Settings prelays adjacent sections. Enumerate only after a font field opens.
        if self.loading.is_some() {
            self.load(ui);
        }
        self.showing = false;
        for (label, default, value, source) in [
            (
                "界面西文字体",
                Category::Western,
                &mut typography.ui_font_family,
                None,
            ),
            (
                "界面中文字体",
                Category::Chinese,
                &mut typography.ui_font_family_zh,
                None,
            ),
            (
                "正文西文字体",
                Category::Western,
                &mut typography.content_font_family,
                None,
            ),
            (
                "正文中文字体",
                Category::Chinese,
                &mut typography.content_font_family_zh,
                None,
            ),
            (
                "源码等宽字体",
                Category::Monospace,
                &mut typography.mono_font_family,
                Some(&mut typography.mono_font_family_source),
            ),
            (
                "源码中文字体",
                Category::Chinese,
                &mut typography.mono_font_family_zh,
                Some(&mut typography.mono_font_family_zh_source),
            ),
            (
                "文件树西文字体",
                Category::Western,
                &mut typography.explorer_font_family,
                None,
            ),
            (
                "文件树中文字体",
                Category::Chinese,
                &mut typography.explorer_font_family_zh,
                None,
            ),
        ] {
            if self.field(ui, label, default, value)
                && let Some(source) = source
            {
                *source = FontSelectionSource::User;
            }
        }
        if !self.showing {
            self.leave();
        }
    }

    pub(super) fn leave(&mut self) {
        self.preview.clear();
    }

    fn load(&mut self, ui: &Ui<'_>) {
        if self.catalog.is_some() {
            return;
        }
        if let Some(pending) = &self.loading {
            match pending.try_recv() {
                Ok(catalog) => self.catalog = Some(catalog),
                Err(mpsc::TryRecvError::Disconnected) => self.catalog = Some(&[]),
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.loading = None;
            return;
        }
        let wake = ui.waker();
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            static CATALOG: OnceLock<Vec<Family>> = OnceLock::new();
            let _ = send.send(CATALOG.get_or_init(system_families).as_slice());
            wake.wake();
        });
        self.loading = Some(receive);
    }

    fn field(
        &mut self,
        ui: &mut Ui<'_>,
        label: &'static str,
        category: Category,
        value: &mut String,
    ) -> bool {
        ui.key(label, |ui| {
            super::layout::row(ui, label, "", |ui| {
                let width = (super::layout::content_width(ui) * 0.56).min(300.);
                let current = self.catalog.and_then(|catalog| resolve(catalog, value));
                let display = if value.is_empty() {
                    "系统默认"
                } else {
                    current.map_or(value.as_str(), |family| family.label())
                };
                let missing = self.catalog.is_some() && !value.is_empty() && current.is_none();
                let trigger = ui
                    .button(display)
                    .menu_chevron()
                    .aria_label(format_args!("{label}，{display}"))
                    .outline()
                    .small()
                    .w(width);
                let trigger = if missing {
                    trigger
                        .icon(IconName::Warning)
                        .tooltip("本机未找到此字体，当前使用备用字体")
                } else {
                    trigger
                }
                .response();
                let open = ui.popover(&trigger).compact().w(300.).children(|ui| {
                    // CPUI also paints the outgoing popover while it fades.
                    // Only a fresh activation may reset the shared search.
                    let opening = trigger.clicked() && !ui.is_inert();
                    if opening {
                        self.load(ui);
                        self.category = category;
                        self.query.clear();
                        self.cursor = None;
                        self.pointer = ui.pointer();
                    }
                    let selected = current.map_or(value.as_str(), |family| family.name);
                    let choice = self.menu(ui, opening, selected);
                    if choice.is_some() {
                        ui.close_popover();
                    }
                    choice
                });
                self.showing |= open.is_some();
                if let Some(Some(choice)) = open {
                    *value = choice;
                    return true;
                }
                false
            })
        })
    }

    fn menu(&mut self, ui: &mut Ui<'_>, opening: bool, selected: &str) -> Option<String> {
        let input = ui.row().w_fill().h(32).px(5).items_center().children(|ui| {
            ui.text_input(&mut self.query)
                .placeholder("搜索字体")
                .aria_label("搜索或输入字体名称")
                .icon(IconName::Search)
                .small()
                .unframed()
                .clearable()
                .max_length(256)
                .w_fill()
                .response()
        });
        if opening {
            ui.focus(&input);
        }
        let filtered = ui.row().w_fill().p(4).children(|ui| {
            ui.segmented(&mut self.category)
                .small()
                .w_fill()
                .aria_label("字体分类")
                .children(|group| {
                    for (category, label) in Category::CHOICES {
                        group.item(category, label);
                    }
                })
        });
        if filtered {
            ui.focus(&input);
        }
        let reset = option(ui, "系统默认", selected.is_empty(), false);
        if reset.clicked() {
            return Some(String::new());
        }
        ui.separator();
        // Keep the search field still when the popup opens above its trigger.
        // Shrinking the list can otherwise flip it to the other side.
        let row_height = option_height(ui);
        let height = (6. * row_height).min((ui.window_size().1 - 202.).max(row_height));
        let Some(catalog) = self.catalog else {
            ui.row()
                .w_fill()
                .h(height + PREVIEW_HEIGHT + 1.)
                .center()
                .children(|ui| {
                    ui.text("正在读取系统字体…").muted();
                });
            return None;
        };
        let query = self.query.trim();
        let (matches, exact) = matching(catalog, self.category, query);
        let changed = input.changed() || filtered || opening;
        if changed {
            self.cursor = None;
        }
        if matches.is_empty() {
            if !ui.is_inert() {
                self.preview.clear();
            }
            ui.row().w_fill().h(height).center().children(|ui| {
                ui.text("未找到匹配的字体").text_sm().muted();
            });
            // Keep an explicit way to configure a font on a different device.
            // A failed search, including Enter, cannot silently overwrite the selection.
            ui.separator();
            let keep = ui.row().w_fill().h(PREVIEW_HEIGHT).center().children(|ui| {
                !query.is_empty()
                    && ui
                        .button("仅保存名称，本机使用备用字体")
                        .ghost()
                        .small()
                        .w_fill()
                        .clicked()
            });
            return keep.then(|| query.to_owned());
        }

        let current = matches.iter().position(|font| font.name == selected);
        let suggested = if query.is_empty() {
            current
        } else {
            exact.or((matches.len() == 1).then_some(0))
        };
        let live = !ui.is_inert() && ui.input().preedit.is_empty();
        let down = live && ui.key_pressed_on(&input, Key::Down);
        let up = live && ui.key_pressed_on(&input, Key::Up);
        let pointer = ui.pointer();
        let moved = live && !changed && !down && !up && self.pointer != pointer;
        if !ui.is_inert() {
            self.pointer = pointer;
        }
        self.cursor = self.cursor.filter(|&i| i < matches.len());
        if up || down {
            let count = matches.len();
            self.cursor = Some(match self.cursor.or(suggested) {
                Some(i) if up => (i + count - 1) % count,
                Some(i) => (i + 1) % count,
                None if up => count - 1,
                None => 0,
            });
        }
        let active = self.cursor.or(suggested);
        let mut choice = None;
        if live
            && input.submitted()
            && let Some(index) = active
        {
            choice = Some(matches[index].name.to_owned());
        }
        ui.key((self.category, query), |ui| {
            let list = ui
                .list(matches.len())
                .row_height(row_height)
                .h(height)
                .show(|ui, index| {
                    let font = matches[index];
                    let row = option(
                        ui,
                        &font.display,
                        current == Some(index),
                        active == Some(index),
                    );
                    if moved && row.hovered() {
                        self.cursor = Some(index);
                        ui.request_repaint();
                    }
                    if row.clicked() {
                        choice = Some(font.name.to_owned());
                    }
                });
            let first = ui.local_mut("first-reveal", || true, std::mem::take);
            if (first || changed || up || down)
                && let Some(index) = active
            {
                ui.scroll_to_row(&list, index);
            }
        });
        ui.separator();
        if let Some(i) = self.cursor.or(suggested) {
            let family = matches[i];
            self.preview
                .show(ui, family.name, family.chinese, family.monospaced);
        } else {
            if !ui.is_inert() {
                self.preview.clear();
            }
            ui.row().w_fill().h(PREVIEW_HEIGHT).center().children(|ui| {
                ui.text(if query.is_empty() {
                    "悬停预览字体"
                } else {
                    "用 ↑ ↓ 选择字体，回车应用"
                })
                .muted()
                .text_sm();
            });
        }
        choice
    }
}

fn option_height(ui: &Ui<'_>) -> f32 {
    (ui.theme().font_size + 15.).max(28.)
}

fn option(ui: &mut Ui<'_>, text: &str, checked: bool, active: bool) -> cpui::Response {
    let theme = ui.theme();
    let height = option_height(ui);
    ui.stack().w_fill().h(height).children(|ui| {
        let fill = if active {
            theme.selection
        } else {
            theme.muted.alpha(0.)
        };
        let response = ui
            .button("")
            .ghost()
            .aria_label(text)
            .metrics(height, 0., 5., theme.font_size, 14.)
            .colors(
                fill,
                theme.muted,
                theme.selection,
                theme.foreground,
                theme.foreground,
            )
            .w_fill()
            .response();
        ui.row()
            .w_fill()
            .h(height)
            .items_center()
            .px(8)
            .gap(6)
            .children(|ui| {
                if checked {
                    ui.icon(IconName::Check).size(14).text_color(theme.accent);
                } else {
                    ui.row().w(14).children(|_| {});
                }
                ui.text(text).truncate().w_fill();
            });
        if response.hovered()
            && ui.measure_text(cpui::Font::ui(theme.font_size), text) > response.rect().w - 36.
        {
            ui.tooltip(&response, text);
        }
        response
    })
}

impl Family {
    fn label(&self) -> &str {
        self.display
            .split_once(" (")
            .map_or(&self.display, |(name, _)| name)
    }
}

fn resolve<'a>(catalog: &'a [Family], query: &str) -> Option<&'a Family> {
    if query.is_empty() {
        return None;
    }
    let name = FontFamily::lookup(query).map_or(query, |f| f.name.as_str());
    catalog.iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

fn matching<'a>(
    catalog: &'a [Family],
    category: Category,
    query: &str,
) -> (Vec<&'a Family>, Option<usize>) {
    let needle = FontFamily::name_key(query);
    let exact = resolve(catalog, query);
    let search = |font: &&Family| font.searchable.contains(&needle);
    let mut results: Vec<_> = catalog
        .iter()
        .filter(search)
        .filter(|font| category.matches(font) || exact.is_some_and(|found| found.name == font.name))
        .collect();
    if results.is_empty() && !needle.is_empty() && category != Category::All {
        results.extend(catalog.iter().filter(search));
    }
    let index = exact.and_then(|font| results.iter().position(|f| f.name == font.name));
    (results, index)
}

fn system_families() -> Vec<Family> {
    #[cfg(windows)]
    let windows_fonts = windows_fonts::collection();
    let mut families: Vec<_> = cpui_render::installed_fonts()
        .iter()
        .map(|font| {
            let name = font.name.as_str();
            let display = name.to_owned();
            let coverage = (known_chinese_family(name), true);
            #[cfg(windows)]
            let (display, coverage) = windows_fonts
                .as_ref()
                .and_then(|collection| windows_fonts::details(collection, name))
                .unwrap_or((display, coverage));
            let mut searchable = FontFamily::name_key(name);
            for alias in font.aliases.iter().chain([&display]) {
                if alias == name {
                    continue;
                }
                searchable.push('\n');
                searchable.push_str(&FontFamily::name_key(alias));
            }
            Family {
                name,
                display,
                searchable,
                chinese: coverage.0,
                western: coverage.1,
                monospaced: font.monospaced,
            }
        })
        .collect();
    #[cfg(windows)]
    for font in noteboard_workspace::font_pack::FONT_FILES {
        let name = font.family;
        if families.iter().any(|f| f.name == name) || super::font_pack::specs(name).len() < 2 {
            continue;
        }
        families.push(Family {
            name,
            display: name.to_owned(),
            searchable: FontFamily::name_key(name),
            chinese: known_chinese_family(name),
            western: true,
            monospaced: true,
        });
    }
    families
}

// When a font backend only exposes names, recognize the usual Chinese family names.
fn known_chinese_family(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        || [
            "yahei",
            "simsun",
            "simhei",
            "kaiti",
            "fangsong",
            "dengxian",
            "pingfang",
            "songti",
            "heiti",
            "jhenghei",
            "mingliu",
            "noto sans sc",
            "noto serif sc",
            "noto sans tc",
            "noto serif tc",
            "noto sans cjk",
            "noto serif cjk",
            "source han",
            "lxgw",
            "sarasa",
            "maple",
            "wenquanyi",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
}

#[cfg(windows)]
mod windows_fonts {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_NORMAL, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
        IDWriteFontFamily,
    };
    use windows::core::{HSTRING, w};

    pub(super) fn collection() -> Option<IDWriteFontCollection> {
        // DirectWrite only queries fonts registered for the current user.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let mut collection = None;
            factory
                .GetSystemFontCollection(&mut collection, false)
                .ok()?;
            collection
        }
    }

    pub(super) fn details(
        collection: &IDWriteFontCollection,
        name: &str,
    ) -> Option<(String, (bool, bool))> {
        unsafe {
            let mut index = 0;
            let mut found = BOOL(0);
            collection
                .FindFamilyName(&HSTRING::from(name), &mut index, &mut found)
                .ok()?;
            if !found.as_bool() {
                return None;
            }
            let family = collection.GetFontFamily(index).ok()?;
            let face = family
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .ok()?;
            let chinese = ['字', '文']
                .into_iter()
                .all(|c| face.HasCharacter(c as u32).is_ok_and(|yes| yes.as_bool()));
            let western = face.HasCharacter('A' as u32).is_ok_and(|yes| yes.as_bool());
            let display = chinese_alias(&family)
                .filter(|alias| alias != name)
                .map_or_else(|| name.to_owned(), |alias| format!("{alias} ({name})"));
            Some((display, (chinese, western)))
        }
    }

    fn chinese_alias(family: &IDWriteFontFamily) -> Option<String> {
        unsafe {
            let names = family.GetFamilyNames().ok()?;
            for locale in [w!("zh-cn"), w!("zh-tw")] {
                let mut index = 0;
                let mut found = BOOL(0);
                names.FindLocaleName(locale, &mut index, &mut found).ok()?;
                if found.as_bool() {
                    let size = names.GetStringLength(index).ok()? as usize;
                    let mut text = vec![0; size + 1];
                    names.GetString(index, &mut text).ok()?;
                    return String::from_utf16(&text[..size])
                        .ok()
                        .map(|s| s.trim().to_owned());
                }
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    #[derive(Default)]
    struct TypographyPage {
        picker: Picker,
        values: TypographySettings,
    }

    impl App for TypographyPage {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.picker.ui(ui, &mut self.values);
        }
    }

    fn click(
        context: &mut Context,
        surface: &mut Offscreen,
        page: &mut TypographyPage,
        label: &str,
    ) {
        let rect = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"));
        context.input.pointer = Some((
            (rect.x0 + rect.x1) as f32 * 0.5,
            (rect.y0 + rect.y1) as f32 * 0.5,
        ));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(surface, page);
        context.input.down = false;
        context.input.released = true;
        context.frame(surface, page);
        context.frame(surface, page);
    }

    #[test]
    fn enter_uses_the_matching_family_and_requires_a_choice_for_ambiguous_searches() {
        let mut page = TypographyPage::default();
        page.picker.catalog = Some(Box::leak(Box::new(["Ink 朝时体", "Ink 专注体"].map(
            |name| Family {
                name,
                display: name.to_owned(),
                searchable: FontFamily::name_key(name),
                chinese: true,
                western: true,
                monospaced: false,
            },
        ))));
        let mut context = Context::new(Theme::light());
        let mut surface = Offscreen::new(640., 790., 1.).unwrap();
        context.frame(&mut surface, &mut page);
        click(
            &mut context,
            &mut surface,
            &mut page,
            "正文中文字体，系统默认",
        );
        context.input.text.push_str("朝时体");
        context.frame(&mut surface, &mut page);
        context.input.keys.push(Key::Enter);
        context.frame(&mut surface, &mut page);
        assert_eq!(page.values.content_font_family_zh, "Ink 朝时体");
        context.frame(&mut surface, &mut page);
        click(
            &mut context,
            &mut surface,
            &mut page,
            "正文中文字体，Ink 朝时体",
        );
        context.input.text.push_str("ink");
        context.frame(&mut surface, &mut page);
        context.input.keys.push(Key::Enter);
        context.frame(&mut surface, &mut page);
        assert!(page.picker.showing);
        assert_eq!(page.values.content_font_family_zh, "Ink 朝时体");
        for key in [Key::Down, Key::Down, Key::Enter] {
            context.input.keys.push(key);
            context.frame(&mut surface, &mut page);
        }
        assert_eq!(page.values.content_font_family_zh, "Ink 专注体");
    }

    #[test]
    fn searches_the_local_name_and_preserves_an_unlisted_preference() {
        let mut page = TypographyPage::default();
        page.picker.catalog = Some(Box::leak(Box::new([Family {
            name: "Test Han",
            display: "华文 (Test Han)".into(),
            searchable: "华文 (test han)".into(),
            chinese: true,
            western: true,
            monospaced: false,
        }])));
        page.values.content_font_family = "Unlisted Custom".into();
        let mut context = Context::new(Theme::light());
        let mut surface = Offscreen::new(580., 770., 1.).unwrap();
        context.frame(&mut surface, &mut page);
        click(
            &mut context,
            &mut surface,
            &mut page,
            "源码中文字体，Maple Mono Normal NF CN",
        );
        context.input.text.push_str("华文");
        context.frame(&mut surface, &mut page);
        click(&mut context, &mut surface, &mut page, "华文 (Test Han)");
        assert_eq!(page.values.mono_font_family_zh, "Test Han");
        assert_eq!(
            page.values.mono_font_family_zh_source,
            FontSelectionSource::User
        );

        click(
            &mut context,
            &mut surface,
            &mut page,
            "界面西文字体，系统默认",
        );
        context.input.text.push_str("Custom Entry");
        context.frame(&mut surface, &mut page);
        context.input.keys.push(Key::Enter);
        context.frame(&mut surface, &mut page);
        assert_eq!(page.values.ui_font_family, "");
        click(
            &mut context,
            &mut surface,
            &mut page,
            "仅保存名称，本机使用备用字体",
        );
        assert_eq!(page.values.ui_font_family, "Custom Entry");
        click(
            &mut context,
            &mut surface,
            &mut page,
            "界面西文字体，Custom Entry",
        );
        click(&mut context, &mut surface, &mut page, "系统默认");
        assert!(page.values.ui_font_family.is_empty());
        assert_eq!(page.values.content_font_family, "Unlisted Custom");
    }
}
