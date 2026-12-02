//! Accessibility: describes the interface as an AccessKit tree and performs requested actions.
//!
//! Widgets record [`Access`]; the tree is built only while assistive technology is on.

use std::ops::Range;

use accesskit::{
    Action, ActionData, ActionRequest, Affine, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo,
    TreeUpdate,
};

use crate::context::Context;
use crate::id::{Id, IdSet};
use crate::input::{Key, Shortcut};
use crate::layout::NONE;

const ROOT: NodeId = NodeId(u64::MAX);

/// A widget visible to assistive technology.
#[derive(Debug, Clone)]
pub(crate) struct Access {
    pub(crate) id: Id,
    pub(crate) node: u32,
    pub(crate) role: Role,
    /// Name, as a range in `strings` (as are the next three).
    pub(crate) label: Range<u32>,
    /// Text content, input text or selected option.
    pub(crate) value: Range<u32>,
    pub(crate) placeholder: Range<u32>,
    /// Form field help and error text.
    pub(crate) description: Range<u32>,
    pub(crate) invalid: bool,
    pub(crate) required: bool,
    pub(crate) toggled: Option<bool>,
    /// `toggled` reports neither on nor off.
    pub(crate) mixed: bool,
    pub(crate) selected: Option<bool>,
    /// The current item of a set, such as the page a navigation link leads to.
    pub(crate) current: Option<accesskit::AriaCurrent>,
    pub(crate) expanded: Option<bool>,
    /// (value, min, max, step) of sliders and progress bars.
    pub(crate) numeric: Option<(f64, f64, f64, Option<f64>)>,
    pub(crate) modal: bool,
    /// Focusable and selectable but not editable.
    pub(crate) read_only: bool,
    /// Announced when it appears or changes.
    pub(crate) live: Option<accesskit::Live>,
    pub(crate) disabled: bool,
    pub(crate) shortcut: Option<Shortcut>,
    pub(crate) sort: Option<accesskit::SortDirection>,
    /// Tree level, from 0 (accesskit is zero-based, unlike `aria-level`).
    pub(crate) level: Option<usize>,
    /// For a list: how many items it has, including those not built.
    pub(crate) size_of_set: Option<usize>,
    /// For a list item: its index among all, from 0.
    pub(crate) position_in_set: Option<usize>,
}

impl Access {
    pub(crate) fn new(id: Id, node: u32, role: Role) -> Access {
        Access {
            id,
            node,
            role,
            label: 0..0,
            value: 0..0,
            placeholder: 0..0,
            description: 0..0,
            invalid: false,
            required: false,
            toggled: None,
            mixed: false,
            selected: None,
            current: None,
            expanded: None,
            numeric: None,
            modal: false,
            read_only: false,
            live: None,
            disabled: false,
            shortcut: None,
            sort: None,
            level: None,
            size_of_set: None,
            position_in_set: None,
        }
    }

    fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        actions(self.role)
            .iter()
            .copied()
            .filter(|&action| !self.disabled && (!self.read_only || action != Action::SetValue))
    }
}

fn node_id(id: Id) -> NodeId {
    NodeId(id.0)
}

/// Roles whose text children form their name or value and are not listed.
fn speaks_for_children(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::ComboBox
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::Tab
            | Role::Link
            | Role::ColumnHeader
            | Role::TreeItem
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::PasswordInput
            | Role::SpinButton
            // Badges, keys and toasts put their text in their value.
            | Role::Label
            | Role::Alert
    )
}

impl Context {
    /// Returns this frame's accessibility tree as a full AccessKit tree update.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{App, Context, Offscreen, Theme, Ui};
    ///
    /// struct Form;
    ///
    /// impl App for Form {
    ///     fn ui(&mut self, ui: &mut Ui<'_>) {
    ///         ui.button("Submit");
    ///     }
    /// }
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let mut target = Offscreen::new(200.0, 100.0, 1.0)?;
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.frame(&mut target, &mut Form);
    ///
    /// let tree = ctx.accessibility();
    /// assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Submit")));
    /// # Ok(())
    /// # }
    /// ```
    pub fn accessibility(&self) -> TreeUpdate {
        let text = |r: &Range<u32>| &self.strings[r.start as usize..r.end as usize];
        let nodes = &self.tree.nodes;
        let floor = self.modal_floor();
        // Find ancestors within the active layer. A modal can be declared inside a background
        // row or accordion item, but its accessibility subtree belongs above that background.
        let mut owner = vec![usize::MAX; nodes.len()];
        for (i, a) in self.access.iter().enumerate() {
            let slot = &mut owner[a.node as usize];
            if *slot == usize::MAX && self.layers[a.node as usize] >= floor {
                *slot = i;
            }
        }
        let parent_of = |i: usize| {
            let mut p = nodes[self.access[i].node as usize].parent;
            while p != NONE {
                let k = owner[p as usize];
                if k != usize::MAX && k != i {
                    return Some(k);
                }
                p = nodes[p as usize].parent;
            }
            None
        };
        let parents: Vec<Option<usize>> = (0..self.access.len()).map(parent_of).collect();
        // Items under a repeated key share ids; adapters reject a tree that lists one twice, so
        // keep the first.
        let mut seen = IdSet::default();
        let hidden: Vec<bool> = self
            .access
            .iter()
            .map(|a| self.layers[a.node as usize] < floor || !seen.insert(a.id))
            .collect();
        // Records anywhere inside a widget named by its text are hidden. Parents are recorded after
        // children, so walk each ancestor chain.
        let shown: Vec<bool> = (0..self.access.len())
            .map(|i| {
                if hidden[i] {
                    return false;
                }
                // Skip empty text (such as blank table cells).
                let a = &self.access[i];
                if matches!(a.role, Role::Label | Role::Heading)
                    && text(&a.label).trim().is_empty()
                    && text(&a.value).trim().is_empty()
                {
                    return false;
                }
                let mut ancestor = parents[i];
                while let Some(p) = ancestor {
                    if hidden[p] || speaks_for_children(self.access[p].role) {
                        return false;
                    }
                    ancestor = parents[p];
                }
                true
            })
            .collect();
        let mut children = vec![Vec::new(); self.access.len()];
        let mut top = Vec::new();
        for i in (0..self.access.len()).filter(|&i| shown[i]) {
            let id = node_id(self.access[i].id);
            match parents[i] {
                Some(p) => children[p].push(id),
                None => top.push(id),
            }
        }

        let mut update = Vec::with_capacity(self.access.len() + 1);
        for (i, a) in self.access.iter().enumerate() {
            if !shown[i] {
                continue;
            }
            let mut node = Node::new(a.role);
            let r = nodes[a.node as usize].rect;
            node.set_bounds(Rect {
                x0: f64::from(r.x),
                y0: f64::from(r.y),
                x1: f64::from(r.right()),
                y1: f64::from(r.bottom()),
            });
            if !a.label.is_empty() {
                node.set_label(text(&a.label));
            }
            let editable = matches!(
                a.role,
                Role::TextInput | Role::MultilineTextInput | Role::PasswordInput | Role::SpinButton
            );
            if !a.value.is_empty() || editable {
                node.set_value(text(&a.value));
            }
            if !a.placeholder.is_empty() {
                node.set_placeholder(text(&a.placeholder));
            }
            if !a.description.is_empty() {
                node.set_description(text(&a.description));
            }
            if let Some(shortcut) = a.shortcut {
                node.set_keyboard_shortcut(shortcut.to_string());
            }
            if a.invalid {
                node.set_invalid(accesskit::Invalid::True);
            }
            if a.required {
                node.set_required();
            }
            if let Some(on) = a.toggled {
                node.set_toggled(if a.mixed {
                    Toggled::Mixed
                } else {
                    Toggled::from(on)
                });
            }
            if let Some(selected) = a.selected {
                node.set_selected(selected);
            }
            if let Some(current) = a.current {
                node.set_aria_current(current);
            }
            if let Some(expanded) = a.expanded {
                node.set_expanded(expanded);
            }
            if let Some((value, min, max, step)) = a.numeric {
                node.set_numeric_value(value);
                node.set_min_numeric_value(min);
                node.set_max_numeric_value(max);
                if let Some(step) = step {
                    node.set_numeric_value_step(step);
                }
            }
            if a.read_only {
                node.set_read_only();
            }
            if a.modal {
                node.set_modal();
            }
            if let Some(sort) = a.sort {
                node.set_sort_direction(sort);
            }
            if let Some(level) = a.level {
                node.set_level(level);
            }
            if let Some(size) = a.size_of_set {
                node.set_size_of_set(size);
            }
            if let Some(position) = a.position_in_set {
                node.set_position_in_set(position);
            }
            if let Some(live) = a.live {
                node.set_live(live);
            }
            if a.disabled {
                node.set_disabled();
            }
            for action in a.actions() {
                node.add_action(action);
            }
            node.set_children(std::mem::take(&mut children[i]));
            update.push((node_id(a.id), node));
        }
        let mut root = Node::new(Role::Window);
        root.set_transform(Affine::scale(f64::from(self.scale)));
        root.set_children(top);
        update.push((ROOT, root));

        // Adapters reject focus on a record the tree leaves out, such as an input inside a widget
        // described as a button.
        let focus = (self.focus)
            .filter(|id| (0..self.access.len()).any(|i| shown[i] && self.access[i].id == *id));
        TreeUpdate {
            nodes: update,
            tree: Some(TreeInfo {
                root: ROOT,
                toolkit_name: Some("CPUI".to_owned()),
                toolkit_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
            tree_id: TreeId::ROOT,
            focus: focus.map_or(ROOT, node_id),
        }
    }

    /// Performs an action requested by assistive technology and returns whether it is supported.
    ///
    /// Supports click, focus, setting input text and stepping a slider, applied next frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// use cpui::accesskit::{Action, ActionRequest, Role, TreeId};
    ///
    /// let tree = ctx.accessibility();
    /// let (button, _) = tree.nodes.iter().find(|(_, node)| node.role() == Role::Button).unwrap();
    /// let request = ActionRequest {
    ///     action: Action::Click,
    ///     target_tree: TreeId::ROOT,
    ///     target_node: *button,
    ///     data: None,
    /// };
    /// assert!(ctx.accessibility_action(request));
    /// ctx.frame(&mut target, &mut app);
    /// # Ok(())
    /// # }
    /// ```
    pub fn accessibility_action(&mut self, request: ActionRequest) -> bool {
        // Only supported actions; disabled widgets ignore them.
        let floor = self.modal_floor();
        let Some(target) = (self.access.iter())
            .filter(|a| self.layers[a.node as usize] >= floor)
            .find(|a| node_id(a.id) == request.target_node)
            .filter(|a| a.actions().any(|action| action == request.action))
        else {
            return false;
        };
        match request.action {
            Action::Click => self.access_click = Some(target.id),
            Action::Focus => {
                self.focus = Some(target.id);
                self.focus_visible = true;
            }
            Action::SetValue => {
                let value = match request.data {
                    Some(ActionData::Value(text)) => text.into(),
                    Some(ActionData::NumericValue(n))
                        if target.role == Role::SpinButton && n.is_finite() =>
                    {
                        // A shortest decimal can name a different integer above 2^53.
                        if n.fract() == 0.0 {
                            format!("{n:.0}")
                        } else {
                            n.to_string()
                        }
                    }
                    _ => return false,
                };
                self.access_value = Some((target.id, value));
            }
            Action::Increment | Action::Decrement => {
                self.focus = Some(target.id);
                // Sliders and number inputs step with Up and Down; Left and Right move the caret.
                let key = if request.action == Action::Increment {
                    Key::Up
                } else {
                    Key::Down
                };
                self.input.keys.push(key);
            }
            _ => return false,
        }
        true
    }
}

fn actions(role: Role) -> &'static [Action] {
    match role {
        Role::Button
        | Role::CheckBox
        | Role::RadioButton
        | Role::Switch
        | Role::ListBoxOption
        | Role::MenuItem
        | Role::Tab
        | Role::Link
        | Role::ColumnHeader
        | Role::TreeItem => &[Action::Click, Action::Focus],
        // Rows are clickable; focus belongs to the table.
        Role::Row => &[Action::Click],
        Role::Table => &[Action::Focus],
        Role::ComboBox => &[Action::Click, Action::Focus],
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput => {
            &[Action::Focus, Action::SetValue]
        }
        Role::Slider => &[Action::Focus, Action::Increment, Action::Decrement],
        Role::SpinButton => &[
            Action::Focus,
            Action::SetValue,
            Action::Increment,
            Action::Decrement,
        ],
        // Splitters move with arrow keys, but the direction depends on orientation: no increment.
        Role::TabList | Role::Splitter => &[Action::Focus],
        _ => &[],
    }
}
