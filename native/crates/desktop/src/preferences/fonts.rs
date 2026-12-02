use std::sync::{OnceLock, mpsc};

use cpui::{IconName, Ui};
use noteboard_settings::{FontSelectionSource, TypographySettings};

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
    current: Option<&'static str>,
}

impl Picker {
    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, typography: &mut TypographySettings) {
        self.load(ui);
        ui.text("字体在下次启动时生效。").muted();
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
            ui.row().w_fill().items_center().gap(6.).children(|ui| {
                ui.text(label).w(106.);
                let display = if value.is_empty() {
                    "系统默认"
                } else {
                    value.as_str()
                };
                let trigger = ui
                    .button(display)
                    .icon(IconName::ChevronDown)
                    .aria_label(format_args!("{label}，{display}"))
                    .outline()
                    .small()
                    .w_fill()
                    .response();
                let open = ui.popover(&trigger).w(284.).children(|ui| {
                    let opening = trigger.clicked() || self.current != Some(label);
                    if opening {
                        self.current = Some(label);
                        self.category = category;
                        self.query.clear();
                    }
                    let choice = self.menu(ui, opening, value);
                    if choice.is_some() {
                        ui.close_popover();
                    }
                    choice
                });
                if open.is_none() && self.current == Some(label) {
                    self.current = None;
                }
                if let Some(Some(choice)) = open {
                    *value = choice;
                    return true;
                }
                false
            })
        })
    }

    fn menu(&mut self, ui: &mut Ui<'_>, opening: bool, selected: &str) -> Option<String> {
        let input = ui
            .text_input(&mut self.query)
            .placeholder("搜索或输入字体名称")
            .aria_label("搜索或输入字体名称")
            .max_length(256)
            .w_fill()
            .response();
        if opening {
            ui.focus(&input);
        }
        let query = self.query.trim();
        if input.submitted() && !query.is_empty() {
            return Some(query.to_owned());
        }
        ui.row().gap(4.).children(|ui| {
            for (category, label) in Category::CHOICES {
                let button = ui.button(label).small();
                let button = if self.category == category {
                    button.outline()
                } else {
                    button.ghost()
                };
                if button.clicked() {
                    self.category = category;
                }
            }
        });
        if ui
            .button("系统默认（跟随系统）")
            .ghost()
            .small()
            .w_fill()
            .clicked()
        {
            return Some(String::new());
        }
        if !query.is_empty()
            && ui
                .button("使用输入的字体")
                .outline()
                .small()
                .w_fill()
                .clicked()
        {
            return Some(query.to_owned());
        }
        let Some(catalog) = self.catalog else {
            ui.text("正在读取系统字体…").muted();
            return None;
        };
        let matches = matching(catalog, self.category, query);
        if matches.is_empty() {
            ui.text("未找到匹配的字体").muted();
            return None;
        }
        let height = (matches.len().min(6) as f32) * 28.;
        let mut choice = None;
        ui.key((self.category, query), |ui| {
            ui.list(matches.len())
                .row_height(28.)
                .h(height)
                .show(|ui, index| {
                    let font = matches[index];
                    let button = ui.button(&font.display).small().w_fill();
                    let button = if font.name == selected {
                        button.icon(IconName::Check).outline()
                    } else {
                        button.ghost()
                    };
                    if button.clicked() {
                        choice = Some(font.name.to_owned());
                    }
                });
        });
        choice
    }
}

fn matching<'a>(catalog: &'a [Family], category: Category, query: &str) -> Vec<&'a Family> {
    let needle = query.to_lowercase();
    let mut results: Vec<_> = catalog
        .iter()
        .filter(|font| category.matches(font) && font.searchable.contains(&needle))
        .collect();
    if results.is_empty() && !needle.is_empty() && category != Category::All {
        results.extend(
            catalog
                .iter()
                .filter(|font| font.searchable.contains(&needle)),
        );
    }
    results
}

fn system_families() -> Vec<Family> {
    #[cfg(windows)]
    let windows_fonts = windows_fonts::collection();
    cpui_render::installed_fonts()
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
            let searchable = display.to_lowercase();
            Family {
                name,
                display,
                searchable,
                chinese: coverage.0,
                western: coverage.1,
                monospaced: font.monospaced,
            }
        })
        .collect()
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
                    return String::from_utf16(&text[..size]).ok();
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
        click(&mut context, &mut surface, &mut page, "使用输入的字体");
        assert_eq!(page.values.ui_font_family, "Custom Entry");
        click(
            &mut context,
            &mut surface,
            &mut page,
            "界面西文字体，Custom Entry",
        );
        click(
            &mut context,
            &mut surface,
            &mut page,
            "系统默认（跟随系统）",
        );
        assert!(page.values.ui_font_family.is_empty());
        assert_eq!(page.values.content_font_family, "Unlisted Custom");
    }
}
