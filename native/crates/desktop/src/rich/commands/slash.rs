//! Slash input lives outside the document until the user chooses or dismisses it.
use super::{
    Command, RichAction, Selection,
    catalog::{self, Item},
};
use crate::{Palette, glyphs::Glyph};
use cpui::{CursorIcon, Key, Place, Rect, Ui};
use std::{cmp::Reverse, sync::LazyLock};

const ROW: f32 = 46.;
const SECTION: f32 = 25.;
const HEADER: f32 = 30.;
const PADDING: f32 = 4.;
const FIRST_SECTION_ROW: usize = 0;
const SECOND_SECTION_ROW: usize = 7;

struct Group(&'static str, &'static str, &'static str, Glyph);
const GROUPS: [Group; 8] = [
    Group(
        "Callouts 提示块",
        "Note, Tip, Important, Warning, Caution",
        "/note, /tip",
        Glyph::Info,
    ),
    Group("表格数据", "标准、紧凑与自定义行列", "/table", Glyph::Table),
    Group(
        "公式与图表",
        "数学公式与 Mermaid 流程图",
        "/math",
        Glyph::Workflow,
    ),
    Group(
        "图片与相册",
        "本地图片、网络图片、拼图与轮播",
        "/img, /grid",
        Glyph::Image,
    ),
    Group(
        "信息图模板",
        "指标看板、时间线、步骤流程与对比",
        "/info",
        Glyph::BarChart3,
    ),
    Group(
        "标题层级 (H1~H6)",
        "包含一级到六级标题",
        "/h1~h6",
        Glyph::Heading,
    ),
    Group(
        "列表类型",
        "任务清单、无序圆点与有序编号",
        "/todo, /list",
        Glyph::List,
    ),
    Group(
        "日期时间",
        "当前日期、当前时刻、日期与时刻",
        "/date, /time",
        Glyph::Calendar,
    ),
];

#[derive(Clone, Copy)]
enum Entry {
    Group(usize),
    Leaf(&'static Item, Option<&'static str>),
    Parameterized,
}

impl Entry {
    fn leaf(item: &'static Item) -> Self {
        Self::Leaf(item, None)
    }

    fn group(self) -> Option<&'static str> {
        if let Self::Group(i) = self {
            Some(GROUPS[i].0)
        } else {
            None
        }
    }

    fn item(self, parameter: Option<&Item>) -> Option<&Item> {
        match self {
            Self::Leaf(item, _) => Some(item),
            Self::Parameterized => parameter,
            Self::Group(_) => None,
        }
    }

    fn shortcut(self, parameter: Option<&Item>) -> (&'static str, &str) {
        match self {
            Self::Group(i) => ("", GROUPS[i].2),
            Self::Leaf(_, Some(alias)) => ("/", alias),
            _ => (
                "",
                self.item(parameter).expect("live slash item").hint.as_str(),
            ),
        }
    }
}

#[derive(Default)]
struct Page {
    rows: Vec<Entry>,
    active: usize,
    hovered: Option<usize>,
    scroll_to_active: bool,
}

pub(in crate::rich) struct Slash {
    target: Selection,
    query: String,
    allow_annotations: bool,
    main: Page,
    sub: Page,
    parameter: Option<Item>,
    in_sub: bool,
    pointer: Option<(f32, f32)>,
    bounds: [Rect; 2],
}

pub(in crate::rich) enum SlashOutcome {
    Active,
    Cancel,
    Apply(RichAction),
}

struct SearchEntry {
    item: &'static Item,
    label: String,
    aliases: String,
    group: String,
    description: String,
}

static SEARCH: LazyLock<Vec<SearchEntry>> = LazyLock::new(|| {
    catalog::items()
        .iter()
        .map(|item| SearchEntry {
            item,
            label: item.label.to_lowercase(),
            aliases: item.aliases.to_lowercase(),
            group: item.group.to_lowercase(),
            description: item.description.to_lowercase(),
        })
        .collect()
});

// One typo, including transposed neighbours. This runs on short command names
// only, without a distance matrix or allocations on each keystroke.
fn close_spelling(a: &[u8], b: &[u8]) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if i == a.len() {
        return true;
    }
    if a.len() < b.len() {
        return a[i..] == b[i + 1..];
    }
    a[i + 1..] == b[i + 1..]
        || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Typo,
    Description,
    Group,
    AliasContains,
    LabelContains(Reverse<usize>),
    ShortcutPrefix,
    ExactAlias,
    LabelPrefix,
    ExactCommand,
}

fn score(
    entry: &'static SearchEntry,
    q: &str,
    short: bool,
    allow_typos: bool,
) -> Option<(Match, Option<&'static str>)> {
    let SearchEntry {
        item,
        label,
        aliases: names,
        group,
        description,
    } = entry;
    let aliases = || names.split_ascii_whitespace();
    Some(if item.hint.trim_start_matches('/') == q {
        (Match::ExactCommand, None)
    } else if label.starts_with(q) {
        (Match::LabelPrefix, None)
    } else if let Some(alias) = aliases().find(|&s| s == q) {
        (Match::ExactAlias, Some(alias))
    } else if let Some(alias) = aliases().find(|s| s.starts_with(q)) {
        (Match::ShortcutPrefix, Some(alias))
    } else if short {
        return None;
    } else if let Some(i) = label.find(q) {
        (Match::LabelContains(Reverse(i)), None)
    } else if let Some(alias) = aliases().find(|s| s.contains(q)) {
        (Match::AliasContains, Some(alias))
    } else if group.contains(q) {
        (Match::Group, None)
    } else if description.contains(q) {
        (Match::Description, None)
    } else if allow_typos
        && let Some(alias) = aliases()
            .find(|s| s.is_ascii() && s.len() >= 3 && close_spelling(s.as_bytes(), q.as_bytes()))
    {
        (Match::Typo, Some(alias))
    } else {
        return None;
    })
}

impl Slash {
    pub(in crate::rich) fn accepts(query: &str) -> bool {
        query.len() <= 240
            && !query.contains(['\r', '\n'])
            && query.chars().count() <= 60
            && query
                .split_once(char::is_whitespace)
                .is_none_or(|(name, _)| catalog::accepts_parameters(name))
    }

    pub(in crate::rich) fn new(target: Selection, allow_annotations: bool, query: &str) -> Self {
        let mut this = Self {
            target,
            allow_annotations,
            query: query.to_owned(),
            main: Page::default(),
            sub: Page::default(),
            parameter: None,
            in_sub: false,
            pointer: None,
            bounds: [Rect::default(); 2],
        };
        this.filter();
        this
    }

    fn filter(&mut self) {
        self.main = Page {
            scroll_to_active: true,
            ..Page::default()
        };
        self.sub = Page::default();
        self.in_sub = false;
        self.parameter = None;
        let q = self.query.trim().to_lowercase();
        let allowed =
            |item: &&Item| self.allow_annotations || !matches!(item.command, Command::Annotation);
        let items = || catalog::items().iter().filter(allowed);
        let rows = &mut self.main.rows;
        if q.is_empty() {
            rows.extend((0..4).map(Entry::Group));
            // Keep the date and task shortcuts on the first page as well as in their groups.
            for hint in ["/link", "/date", "/todo", "/code", "/fold"] {
                if let Some(item) = items().find(|i| i.hint == hint) {
                    rows.push(Entry::leaf(item));
                }
            }
            rows.extend((4..7).map(Entry::Group));
            if let Some(item) = items().find(|i| {
                matches!(
                    i.command,
                    Command::Container(noteboard_document::ContainerKind::Quote)
                )
            }) {
                rows.push(Entry::leaf(item));
            }
            rows.push(Entry::Group(7));
            for item in items().filter(|i| i.group.is_empty()) {
                if !rows
                    .iter()
                    .any(|e| matches!(e, Entry::Leaf(other, _) if std::ptr::eq(*other, item)))
                {
                    rows.push(Entry::leaf(item));
                }
            }
        } else if q.contains(char::is_whitespace) {
            self.parameter = catalog::parameterized(self.query.trim());
            if self.parameter.is_some() {
                rows.push(Entry::Parameterized);
            }
        } else {
            let short = q.is_ascii() && q.len() <= 2;
            let allow_typos =
                (3..=24).contains(&q.len()) && q.bytes().all(|b| b.is_ascii_alphanumeric());
            let mut scored: Vec<_> = SEARCH
                .iter()
                .filter(|entry| allowed(&entry.item))
                .filter_map(|entry| {
                    let (rank, alias) = score(entry, &q, short, allow_typos)?;
                    Some((Reverse(rank), Entry::Leaf(entry.item, alias)))
                })
                .collect();
            scored.sort_by_key(|&(rank, _)| rank);
            let mut approximate = 0;
            for (Reverse(rank), entry) in scored {
                if rank == Match::Typo {
                    approximate += 1;
                    if approximate > 3 {
                        break;
                    }
                }
                rows.push(entry);
            }
        }
    }

    fn expand(&mut self, focus: bool) {
        let group = self.main.active_group();
        self.sub = Page::default();
        if let Some(name) = group {
            self.sub.rows.extend(
                catalog::items()
                    .iter()
                    .filter(|item| item.group == name)
                    .map(Entry::leaf),
            );
            self.sub.scroll_to_active = true;
        }
        self.in_sub = focus && !self.sub.rows.is_empty();
    }

    fn choose(&mut self, child: bool) -> Option<RichAction> {
        let page = if child { &self.sub } else { &self.main };
        let entry = *page.rows.get(page.active)?;
        if entry.group().is_some() {
            self.expand(true);
            return None;
        }
        Some(
            entry
                .item(self.parameter.as_ref())?
                .command
                .clone()
                .action(self.target.clone()),
        )
    }

    pub(in crate::rich) fn update(&mut self, text: &str, keys: &[Key]) -> SlashOutcome {
        if !self.sub.rows.is_empty() && keys.iter().any(|k| matches!(k, Key::Left | Key::Escape)) {
            self.in_sub = false;
            self.sub = Page::default();
            return SlashOutcome::Active;
        }
        if keys.contains(&Key::Escape) {
            return SlashOutcome::Apply(self.literal());
        }
        if keys.contains(&Key::Backspace) {
            if self.query.pop().is_none() {
                return SlashOutcome::Cancel;
            }
            self.filter();
        }
        if !text.is_empty() {
            self.query.push_str(text);
            if !Self::accepts(&self.query) {
                return SlashOutcome::Apply(self.literal());
            }
            self.filter();
            if !keys.contains(&Key::Enter) {
                return SlashOutcome::Active;
            }
        }
        if keys.contains(&Key::Down) || keys.contains(&Key::Up) {
            let page = if self.in_sub {
                &mut self.sub
            } else {
                &mut self.main
            };
            let count = page.rows.len();
            if count > 0 {
                let delta = if keys.contains(&Key::Down) {
                    1
                } else {
                    count - 1
                };
                page.active = (page.active + delta) % count;
                page.scroll_to_active = true;
                if !self.in_sub {
                    self.expand(false);
                }
            }
        } else if keys.contains(&Key::Right) && !self.in_sub {
            self.expand(true);
        } else if keys.contains(&Key::Enter) {
            if self.main.rows.is_empty() {
                return SlashOutcome::Apply(self.literal());
            }
            if let Some(action) = self.choose(self.in_sub) {
                return SlashOutcome::Apply(action);
            }
        }
        SlashOutcome::Active
    }

    pub(in crate::rich) fn literal(&self) -> RichAction {
        let (from, to) = self.target.clone();
        RichAction::ReplaceSelection {
            from,
            to,
            text: format!("/{}", self.query),
        }
    }

    pub(in crate::rich) fn query(&self) -> &str {
        &self.query
    }

    pub(in crate::rich) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        caret: Rect,
        palette: Palette,
    ) -> Option<RichAction> {
        let pointer = ui.pointer();
        if ui.input().pressed
            && self.bounds[0].w > 0.
            && pointer.is_some_and(|(x, y)| !self.bounds.iter().any(|r| r.contains(x, y)))
        {
            return Some(self.literal());
        }
        let moved = self.pointer != pointer || ui.input().scroll != 0.;
        self.pointer = pointer;
        let (w, h) = ui.window_size();
        let width = (w - 16.).clamp(1., 300.);
        let root = self.query.trim().is_empty();
        let height = (self.main.height(root).min(330.) + HEADER).min((h - 16.).max(1.));
        let y = if caret.bottom() + height + 12. <= h || caret.y < height + 12. {
            caret.bottom() + 5.
        } else {
            caret.y - height - 5.
        };
        // Reserve the nearer free side before hover so the group never moves away
        // from the pointer while its submenu opens.
        let sw = (w - 16.).clamp(1., 290.);
        let mut x = caret.x.clamp(8., (w - width - 8.).max(8.));
        let left = 12. + sw;
        let right = w - left - width;
        if right >= 8. && x > right && x < left {
            x = if x - right <= left - x { right } else { left };
        }
        let rect = Rect::new(x, y.clamp(8., (h - height - 8.).max(8.)), width, height);
        self.bounds = [rect, Rect::default()];
        let event = ui.key("slash-main", |ui| {
            self.main.draw(
                ui,
                rect,
                Header::Search(&self.query),
                palette,
                self.parameter.as_ref(),
                moved,
            )
        });
        if event.clicked {
            ui.request_repaint();
            if let Some(action) = self.choose(false) {
                return Some(action);
            }
        } else if event.changed {
            self.expand(false);
            ui.request_repaint();
        }
        if let Some(group) = self.main.active_group()
            && let Some(y) = event.active_y
            && !self.sub.rows.is_empty()
        {
            let sh = (self.sub.height(false) + HEADER)
                .min(370.)
                .min((h - 16.).max(1.));
            let x = if rect.right() + sw + 12. <= w || w - rect.right() >= rect.x {
                rect.right() + 4.
            } else {
                rect.x - sw - 4.
            };
            let sub = Rect::new(
                x.clamp(8., (w - sw - 8.).max(8.)),
                y.clamp(8., (h - sh - 8.).max(8.)),
                sw,
                sh,
            );
            self.bounds[1] = sub;
            let event = ui.key(("slash-sub", self.main.active), |ui| {
                self.sub
                    .draw(ui, sub, Header::Group(group), palette, None, moved)
            });
            if event.clicked {
                return self.choose(true);
            }
            if event.changed {
                self.in_sub = true;
                ui.request_repaint();
            }
        }
        None
    }
}

#[derive(Default)]
struct Event {
    changed: bool,
    clicked: bool,
    active_y: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use noteboard_document::SemanticAnchor;

    fn slash(query: &str) -> Slash {
        let at = SemanticAnchor::block(0);
        Slash::new((at.clone(), at), true, query)
    }

    #[test]
    fn short_queries_show_the_matching_shortcuts_in_catalog_order() {
        let menu = slash("D");
        let matches: Vec<_> = menu
            .main
            .rows
            .iter()
            .map(|row| (row.item(None).unwrap().hint.as_str(), row.shortcut(None)))
            .collect();
        assert_eq!(
            matches[..3],
            [
                ("/caution", ("/", "danger")),
                ("/mermaid", ("/", "diagram")),
                ("/date", ("/", "date")),
            ]
        );
        assert!(matches.iter().all(|(_, (_, alias))| alias.starts_with('d')));
        assert_eq!(slash("danger").main.rows[0].shortcut(None), ("/", "danger"));
        assert_eq!(slash("date").main.rows[0].shortcut(None), ("", "/date"));
        assert_eq!(menu.main.key_hint(), "↑↓ 选择 · Enter 确认");
        assert_eq!(slash("").main.key_hint(), "↑↓ 选择 · → 展开");
        assert_eq!(slash("zz").main.key_hint(), "");
    }

    #[test]
    fn keyboard_reveal_places_the_submenu_at_the_scrolled_group_in_the_same_frame() {
        let mut menu = slash("");
        let list_height = 330.;
        let rect = Rect::new(0., 20., 300., HEADER + list_height);
        let mut offset = 0.;
        let group_index = menu
            .main
            .rows
            .iter()
            .enumerate()
            .skip(SECOND_SECTION_ROW)
            .find(|(_, row)| row.group().is_some())
            .unwrap()
            .0;
        for _ in 0..group_index {
            menu.update("", &[Key::Down]);
            assert!(menu.main.scroll_to_active);
            offset = menu.main.reveal_offset(true, list_height, offset);
        }
        assert_eq!(menu.main.active, group_index);
        assert!(!menu.sub.rows.is_empty());
        let y = Some(rect.bottom() - ROW - PADDING);
        assert_eq!(menu.main.active_y(true, rect, list_height, 0.), None);
        assert_eq!(menu.main.active_y(true, rect, list_height, offset), y);
        assert_eq!(menu.main.reveal_offset(true, list_height, offset), offset);

        for _ in group_index..menu.main.rows.len() {
            menu.update("", &[Key::Down]);
            offset = menu.main.reveal_offset(true, list_height, offset);
        }
        assert_eq!(offset, 0.);
        assert_eq!(
            menu.main.active_y(true, rect, list_height, offset),
            Some(rect.y + HEADER + SECTION + PADDING)
        );
    }

    #[test]
    fn typo_backspace_and_space_keep_the_query_or_place_the_literal_text() {
        let mut menu = slash("daet");
        for keys in [&[][..], &[Key::Backspace][..]] {
            menu.update("", keys);
            assert!(
                menu.main
                    .rows
                    .iter()
                    .any(|row| row.item(None).is_some_and(|i| i.hint == "/date"))
            );
        }
        let SlashOutcome::Apply(RichAction::ReplaceSelection { text, .. }) =
            menu.update(" ", &[Key::Enter])
        else {
            panic!("space must finish literal input")
        };
        assert_eq!(text, "/dae ");
        assert!(!Slash::accepts("date "));
        assert!(Slash::accepts("tbl 2*3 right"));
    }
}

#[derive(Clone, Copy)]
enum Header<'a> {
    Search(&'a str),
    Group(&'a str),
}

impl Page {
    fn active_group(&self) -> Option<&'static str> {
        self.rows.get(self.active).and_then(|entry| entry.group())
    }

    fn height(&self, root: bool) -> f32 {
        Self::row_top(self.rows.len().max(1), root) + PADDING
    }

    fn row_top(index: usize, root: bool) -> f32 {
        let sections = if root {
            1 + usize::from(index >= SECOND_SECTION_ROW)
        } else {
            0
        };
        PADDING + ROW * index as f32 + SECTION * sections as f32
    }

    fn reveal_offset(&self, root: bool, height: f32, offset: f32) -> f32 {
        if self.active == 0 {
            return 0.;
        }
        let top = Self::row_top(self.active, root);
        let min = (top + ROW + PADDING - height).clamp(0., top);
        offset.clamp(min, top).min(self.max_offset(root, height))
    }

    fn max_offset(&self, root: bool, height: f32) -> f32 {
        (self.height(root) - height).max(0.)
    }

    fn active_y(&self, root: bool, rect: Rect, height: f32, offset: f32) -> Option<f32> {
        let top = Self::row_top(self.active, root) - offset;
        (top < height && top + ROW > 0.).then(|| rect.y + HEADER + top.max(0.))
    }

    fn key_hint(&self) -> &'static str {
        match self.rows.get(self.active) {
            Some(Entry::Group(_)) => "↑↓ 选择 · → 展开",
            Some(_) => "↑↓ 选择 · Enter 确认",
            None => "",
        }
    }

    fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        rect: Rect,
        header: Header<'_>,
        p: Palette,
        param: Option<&Item>,
        moved: bool,
    ) -> Event {
        let mut event = Event::default();
        let root = matches!(header, Header::Search(q) if q.trim().is_empty());
        let reveal = std::mem::take(&mut self.scroll_to_active);
        ui.overlay(Place::At(rect.x, rect.y))
            .w(rect.w)
            .h(rect.h)
            .bg(p.bar)
            .border(1, p.border)
            .rounded(8)
            .shadow_lg()
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(HEADER - 1.)
                    .px(10)
                    .items_center()
                    .children(|ui| {
                        let (title, hint, color) = match header {
                            Header::Group(name) => (
                                name.to_owned(),
                                format!("{} 个选项", self.rows.len()),
                                p.accent,
                            ),
                            Header::Search(q) => (
                                if root {
                                    "插入内容".to_owned()
                                } else {
                                    format!("/{q}")
                                },
                                self.key_hint().to_owned(),
                                p.muted,
                            ),
                        };
                        ui.text(&title)
                            .font_semibold()
                            .text_size(11)
                            .text_color(color)
                            .truncate()
                            .w_fill();
                        if !hint.is_empty() && rect.w >= 240. && title.chars().count() <= 14 {
                            ui.text(hint).text_size(10).text_color(p.muted);
                        }
                    });
                ui.row().h(1.).w_fill().bg(p.border).children(|_| {});
                let height = (rect.h - HEADER).max(1.);
                let (_, viewport) =
                    ui.scroll()
                        .w_fill()
                        .h(height)
                        .p(PADDING)
                        .scrollbar(cpui::Scrollbar::Auto)
                        .children_with_response(|ui| {
                            let previous = self.hovered.take();
                            if self.rows.is_empty() {
                                ui.row().h(ROW).w_fill().center().children(|ui| {
                                    ui.text("无匹配命令").text_size(13).muted();
                                });
                            }
                            for (index, &entry) in self.rows.iter().enumerate() {
                                if root && matches!(index, FIRST_SECTION_ROW | SECOND_SECTION_ROW) {
                                    ui.row().h(SECTION).w_fill().px(10).items_center().children(
                                        |ui| {
                                            ui.text(if index == FIRST_SECTION_ROW {
                                                "常用"
                                            } else {
                                                "更多"
                                            })
                                            .font_semibold()
                                            .text_size(10)
                                            .text_color(p.muted);
                                        },
                                    );
                                }
                                let selected = index == self.active;
                                let response = ui.key(index, |ui| {
                                    draw_row(ui, entry, param, p, selected, rect.w - 10.)
                                });
                                if response.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                    self.hovered = Some(index);
                                    if response.clicked() || moved && !reveal {
                                        event.changed = !selected || previous != Some(index);
                                        self.active = index;
                                        event.clicked = response.clicked();
                                    }
                                }
                            }
                        });
                let has_submenu = root && self.active_group().is_some();
                if reveal || has_submenu {
                    let offset = ui.scroll_offset(&viewport);
                    let offset = if reveal {
                        let target = self.reveal_offset(root, height, offset);
                        ui.set_scroll_offset(&viewport, target);
                        target
                    } else {
                        offset.min(self.max_offset(root, height))
                    };
                    if has_submenu {
                        // A reveal changes the scroll offset in this frame. Use that same
                        // offset instead of the previous frame's row rectangle.
                        let scale = ui.scale_factor();
                        let offset = (offset * scale).round() / scale;
                        event.active_y = self.active_y(root, rect, height, offset);
                    }
                }
            });
        event
    }
}

fn draw_row(
    ui: &mut Ui<'_>,
    entry: Entry,
    param: Option<&Item>,
    p: Palette,
    active: bool,
    width: f32,
) -> cpui::Response {
    let (label, desc, icon) = match entry {
        Entry::Group(i) => {
            let g = &GROUPS[i];
            (g.0, g.1, g.3)
        }
        _ => {
            let item = entry.item(param).expect("live slash item");
            (item.label.as_str(), item.description.as_str(), item.icon)
        }
    };
    let (prefix, hint) = entry.shortcut(param);
    let group = entry.group().is_some();
    let ink = match entry.item(param).map(|item| &item.command) {
        Some(Command::Block(node)) if node["type"] == "githubAlert" => node["attrs"]["kind"]
            .as_str()
            .and_then(noteboard_document::CalloutKind::from_name)
            .map_or(p.accent, |kind| {
                crate::rich::containers::preset_color(kind, p)
            }),
        _ if active => p.accent,
        _ => p.muted,
    };
    ui.stack().w_fill().h(ROW).children(|ui| {
        let response = ui
            .canvas(width.max(1.), ROW)
            .aria_label(label)
            .aria_role(cpui::accesskit::Role::MenuItem)
            .paint(|paint| {
                if active {
                    paint.rounded(Rect::new(0., 0., width, ROW), 6., p.selected);
                }
            });
        ui.row()
            .w_fill()
            .h(ROW)
            .px(10)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.stack()
                    .size(30., 30.)
                    .rounded(6.)
                    .border(1., p.border)
                    .bg(if active { p.bar } else { p.paper })
                    .center()
                    .children(|ui| {
                        ui.canvas(17., 17.).decorative().paint(|p| {
                            p.bitmap(&icon.bitmap(ink), Rect::new(0., 0., 17., 17.));
                        });
                    });
                ui.column().w_fill().gap(1.).children(|ui| {
                    ui.text(label)
                        .w_fill()
                        .truncate()
                        .text_size(13.)
                        .font_weight(cpui::FontWeight(500))
                        .text_color(p.ink);
                    ui.text(desc)
                        .w_fill()
                        .truncate()
                        .text_size(11.)
                        .text_color(p.muted);
                });
                if !hint.is_empty() && width > 230. && prefix.len() + hint.chars().count() <= 14 {
                    ui.row().px(5).py(2).rounded(4.).bg(p.hover).children(|ui| {
                        ui.text(format_args!("{prefix}{hint}"))
                            .mono()
                            .text_size(10.5)
                            .text_color(p.muted);
                    });
                }
                if group {
                    ui.icon(cpui::IconName::ChevronRight)
                        .size(13.)
                        .text_color(ink);
                }
            });
        response
    })
}
