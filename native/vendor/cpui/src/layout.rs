//! Flex layout: fits content bottom-up, distributes space top-down, then places.
//!
//! Nodes are stored in preorder, so subtrees are contiguous. Buffers are reused across frames.

use cpui_render::Rect;

use crate::style::{Align, Direction, Sizing, Style};

/// How a node floating above other content is positioned.
///
/// # Examples
///
/// ```
/// # use cpui::{Place, Style};
/// # cpui::doctest::show(move |ui| {
/// let more = ui.button("More").response();
/// let surface = ui.theme().surface;
/// ui.overlay(Place::Below(more.rect())).style(Style::column().p(8).bg(surface)).children(|ui| {
///     ui.text("Shown below the button");
/// });
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// 4 logical pixels below the rectangle, left-aligned; above it if only that side has room.
    Below(Rect),
    /// 4 logical pixels from `side` of the rectangle `anchor`, on the opposite side if only that
    /// one has room. Along that side it starts where the rectangle starts, is centered on it or
    /// ends where it ends, as `align` is [`Align::Start`], [`Align::Center`] or [`Align::End`];
    /// any other alignment is the start.
    Anchored {
        /// The rectangle to stay beside, in window logical pixels.
        anchor: Rect,
        /// The side of it to appear on.
        side: Side,
        /// Where along that side.
        align: Align,
    },
    /// Top left at `(x, y)`, in window logical pixels.
    At(f32, f32),
    /// In the middle of the window.
    Center,
    /// Filling the window.
    Fill,
    /// Against `side` of the window, with no gap, starting at the window's top or left.
    Edge(Side),
}

/// A side of a rectangle, for what appears beside it.
///
/// # Examples
///
/// ```
/// # use cpui::Side;
/// # cpui::doctest::show(move |ui| {
/// let help = ui.button("Help").response();
/// ui.popover(&help).side(Side::Right).children(|ui| {
///     ui.text("Shown to the right of the button");
/// });
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// Above.
    Top,
    /// To the right.
    Right,
    /// Below.
    #[default]
    Bottom,
    /// To the left.
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Pin {
    /// Distances from the parent's right and top.
    Right { right: f32, top: f32 },
    /// Distances from the parent's left and bottom.
    Bottom { left: f32, bottom: f32 },
}

impl Pin {
    fn origin(self, parent: Rect, size: Rect) -> (f32, f32) {
        match self {
            Pin::Right { right, top } => (parent.right() - right - size.w, parent.y + top),
            Pin::Bottom { left, bottom } => (parent.x + left, parent.bottom() - bottom - size.h),
        }
    }
}

/// Gap from a float to its anchor and the window edges, in logical pixels.
pub(crate) const FLOAT_GAP: f32 = 4.0;

pub(crate) const NONE: u32 = u32::MAX;

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub(crate) style: Style,
    /// Leaf content size in logical pixels, without padding.
    pub(crate) content: (f32, f32),
    pub(crate) parent: u32,
    first: u32,
    last: u32,
    next: u32,
    pub(crate) end: u32,
    /// Scroll offset along the layout direction, in logical pixels.
    pub(crate) scroll: f32,
    pub(crate) rect: Rect,
    /// Total child length along the layout direction, with gaps, without padding.
    pub(crate) extent: f32,
    /// Sized during growth because its share broke its minimum or maximum.
    frozen: bool,
    /// May be narrower than its content: shrinkable text and non-fixed containers of it.
    shrink: bool,
    /// Minimum content width: widest unbreakable unit, or the ellipsis.
    min_content: f32,
    min_w: f32,
    /// Floating: takes no space in the parent.
    pub(crate) float: Option<Place>,
    /// Pinned: takes no space and does not scroll.
    pin: Option<Pin>,
    line: u32,
    /// Content top to first baseline; negative without text.
    baseline: f32,
}

impl Node {
    fn detached(&self) -> bool {
        self.float.is_some() || self.pin.is_some()
    }

    fn wraps(&self) -> bool {
        self.style.wrap && self.style.direction == Direction::Row
    }
}

#[derive(Default)]
pub(crate) struct Tree {
    pub(crate) nodes: Vec<Node>,
    open: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

impl Tree {
    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        self.open.clear();
    }

    pub(crate) fn current(&self) -> u32 {
        self.open.last().copied().unwrap_or(NONE)
    }

    pub(crate) fn open(&mut self, style: Style) -> u32 {
        let index = self.nodes.len() as u32;
        let parent = self.current();
        self.nodes.push(Node {
            style,
            content: (0.0, 0.0),
            parent,
            first: NONE,
            last: NONE,
            next: NONE,
            end: NONE,
            scroll: 0.0,
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            extent: 0.0,
            frozen: false,
            shrink: false,
            min_content: 0.0,
            min_w: 0.0,
            float: None,
            pin: None,
            line: 0,
            baseline: -1.0,
        });
        if parent != NONE {
            let p = &mut self.nodes[parent as usize];
            let previous = p.last;
            p.last = index;
            if previous == NONE {
                p.first = index;
            } else {
                self.nodes[previous as usize].next = index;
            }
        }
        self.open.push(index);
        index
    }

    pub(crate) fn open_float(&mut self, style: Style, place: Place) -> u32 {
        let index = self.open(style);
        self.nodes[index as usize].float = Some(place);
        index
    }

    pub(crate) fn pinned(&mut self, style: Style, size: (f32, f32), pin: Pin) -> u32 {
        let index = self.leaf(style.w(size.0).h(size.1), (0.0, 0.0));
        self.nodes[index as usize].pin = Some(pin);
        index
    }

    pub(crate) fn close(&mut self) {
        if let Some(index) = self.open.pop() {
            self.nodes[index as usize].end = self.nodes.len() as u32;
        }
    }

    pub(crate) fn leaf(&mut self, style: Style, content: (f32, f32)) -> u32 {
        let index = self.open(style);
        self.nodes[index as usize].content = content;
        self.close();
        index
    }

    /// A text leaf that can narrow from `content` to `min_content`.
    pub(crate) fn wrap_leaf(&mut self, style: Style, content: (f32, f32), min_content: f32) -> u32 {
        let index = self.leaf(style, content);
        let node = &mut self.nodes[index as usize];
        (node.shrink, node.min_content) = (true, min_content);
        index
    }

    pub(crate) fn set_baseline(&mut self, index: u32, baseline: f32) {
        self.nodes[index as usize].baseline = baseline;
    }

    /// Distance from the node's top to its first baseline; valid after heights are known.
    ///
    /// Containers use the first child's. Textless, empty and wrapping nodes use the bottom.
    fn baseline_of(&self, n: u32) -> f32 {
        let node = &self.nodes[n as usize];
        let top = node.style.padding.top;
        if node.first == NONE {
            return if node.baseline >= 0.0 {
                top + node.baseline
            } else {
                node.rect.h
            };
        }
        let mut child = node.first;
        while child != NONE && self.nodes[child as usize].detached() {
            child = self.nodes[child as usize].next;
        }
        if child == NONE || node.wraps() {
            return node.rect.h;
        }
        let c = &self.nodes[child as usize];
        let inner = (node.rect.h - top - node.style.padding.bottom).max(0.0);
        let down = match node.style.direction {
            Direction::Column => {
                // A column's first child position depends on the total height.
                let (mut used, mut count) = (0.0f32, 0u32);
                let mut k = node.first;
                while k != NONE {
                    let kid = &self.nodes[k as usize];
                    if !kid.detached() {
                        (used, count) = (used + kid.rect.h, count + 1);
                    }
                    k = kid.next;
                }
                used += node.style.main_gap() * count.saturating_sub(1) as f32;
                offset(node.style.main, (inner - used).max(0.0), count)
            }
            Direction::Row | Direction::Stack => {
                let align = c.style.align_self.unwrap_or(node.style.cross);
                offset(align, (inner - c.rect.h).max(0.0), 1)
            }
        };
        top + down + self.baseline_of(child)
    }

    #[cfg(test)]
    pub(crate) fn layout(&mut self) {
        self.layout_widths();
        self.layout_heights();
    }

    /// Widths come first: the caller then wraps text and writes back its height.
    pub(crate) fn layout_widths(&mut self) {
        while !self.open.is_empty() {
            self.close();
        }
        self.fit(Axis::X);
        self.grow(Axis::X);
    }

    pub(crate) fn layout_heights(&mut self) {
        self.fit(Axis::Y);
        self.grow(Axis::Y);
        self.place();
    }

    /// Children follow parents, so reverse order is bottom-up.
    fn fit(&mut self, axis: Axis) {
        for i in (0..self.nodes.len()).rev() {
            let node = &self.nodes[i];
            let (pad, sizing, content) = match axis {
                Axis::X => (
                    node.style.padding.left + node.style.padding.right,
                    node.style.width,
                    node.content.0,
                ),
                Axis::Y => (
                    node.style.padding.top + node.style.padding.bottom,
                    node.style.height,
                    node.content.1,
                ),
            };
            let along = main_axis(node.style.direction) == Some(axis);
            let wraps = node.wraps();
            // Baseline row: maximum heights above and below the baseline.
            let by_baseline = axis == Axis::Y && node.style.direction == Direction::Row && !wraps;
            let (mut above, mut below) = (0.0f32, 0.0f32);
            let (mut sum, mut max, mut count) = (0.0f32, 0.0f32, 0u32);
            let (mut min_sum, mut min_max, mut shrink) = (0.0f32, 0.0f32, false);
            let (mut lines, mut line_max, mut line) = (0.0f32, 0.0f32, 0u32);
            let mut child = node.first;
            while child != NONE {
                let c = &self.nodes[child as usize];
                if c.detached() {
                    child = c.next;
                    continue;
                }
                let size = get(c.rect, axis);
                if c.line != line {
                    lines += line_max + node.style.gaps().1;
                    (line, line_max) = (c.line, 0.0);
                }
                line_max = line_max.max(size);
                if by_baseline && c.style.align_self.unwrap_or(node.style.cross) == Align::Baseline
                {
                    let baseline = self.baseline_of(child);
                    (above, below) = (above.max(baseline), below.max(size - baseline));
                }
                (sum, max, count) = (sum + size, max.max(size), count + 1);
                (min_sum, min_max, shrink) =
                    (min_sum + c.min_w, min_max.max(c.min_w), shrink || c.shrink);
                child = c.next;
            }
            let gaps = node.style.main_gap() * count.saturating_sub(1) as f32;
            let (inner, min_inner) = match count {
                0 => (
                    content,
                    if node.shrink {
                        node.min_content
                    } else {
                        content
                    },
                ),
                // A clipping container scrolls and ignores content size, except up to a max size.
                _ if along && node.style.clip && limits(&node.style, axis).1.is_infinite() => {
                    (0.0, 0.0)
                }
                // Wrapping: as wide as the widest child, as high as all lines.
                _ if wraps && axis == Axis::X && node.style.columns > 0 => {
                    // Fixed columns: each as wide as the widest cell.
                    let n = node.style.columns as f32;
                    (max * n + node.style.main_gap() * (n - 1.0), min_max)
                }
                _ if wraps && axis == Axis::X && node.style.column_min > 0.0 => {
                    let n = count as f32;
                    (node.style.column_min * n + gaps, min_max)
                }
                _ if wraps && axis == Axis::X => (sum + gaps, min_max),
                _ if wraps => (lines + line_max, 0.0),
                _ if along => (sum + gaps, min_sum + gaps),
                _ => (max.max(above + below), min_max),
            };
            // Aspect ratio sets the content-sized side from the other.
            let ratio = node.style.aspect_ratio.filter(|r| *r > 0.0 && sizing == Sizing::Fit);
            let fixed = match (sizing, ratio, axis) {
                (Sizing::Fixed(v), ..) => Some(v),
                (_, Some(ratio), Axis::Y) => Some(node.rect.w / ratio),
                (_, Some(ratio), Axis::X) => match node.style.height {
                    Sizing::Fixed(h) => Some(h * ratio),
                    _ => None,
                },
                _ => None,
            };
            let node = &mut self.nodes[i];
            let style = node.style;
            set(
                &mut node.rect,
                axis,
                clamp(&style, axis, fixed.unwrap_or(inner + pad)),
            );
            if axis == Axis::X {
                node.min_w = clamp(&style, axis, fixed.unwrap_or(min_inner + pad));
                node.shrink = fixed.is_none()
                    && (shrink || (count == 0 && node.shrink) || (wraps && count > 0));
            }
        }
    }

    /// Top-down: percent children take a fraction, growing children share the rest by weight.
    fn grow(&mut self, axis: Axis) {
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if node.first == NONE {
                continue;
            }
            let pad = match axis {
                Axis::X => node.style.padding.left + node.style.padding.right,
                Axis::Y => node.style.padding.top + node.style.padding.bottom,
            };
            let inner = (get(node.rect, axis) - pad).max(0.0);
            let along = main_axis(node.style.direction) == Some(axis);
            let gap = node.style.main_gap();
            let wraps = node.wraps();
            // Own alignment wins. In a stack, `main` is horizontal and `cross` vertical.
            let stacked = node.style.direction == Direction::Stack;
            let (main, cross) = (node.style.main, node.style.cross);
            let aligned = move |c: &Style| match (stacked, axis) {
                (true, Axis::X) => c.justify_self.unwrap_or(main),
                _ => c.align_self.unwrap_or(cross),
            };

            // Size the unweighted children and total their lengths and weights.
            let (mut fixed, mut weight, mut count) = (0.0f32, 0.0f32, 0u32);
            let window = get(self.nodes[0].rect, axis);
            let mut child = node.first;
            while child != NONE {
                let c = &mut self.nodes[child as usize];
                if c.pin.is_some() {
                    child = c.next;
                    continue;
                }
                if let Some(place) = c.float {
                    // Floats fit content up to the window width; filling ones take the window.
                    let size = match place {
                        Place::Fill => window,
                        _ if axis == Axis::X && c.shrink => {
                            get(c.rect, axis).min(window - 2.0 * FLOAT_GAP).max(c.min_w)
                        }
                        _ => get(c.rect, axis),
                    };
                    set(&mut c.rect, axis, clamp(&c.style, axis, size));
                    child = c.next;
                    continue;
                }
                let sizing = match axis {
                    Axis::X => c.style.width,
                    Axis::Y => c.style.height,
                };
                c.frozen = false;
                let shrinks = axis == Axis::X && c.shrink;
                match sizing {
                    Sizing::Percent(p) => set(&mut c.rect, axis, clamp(&c.style, axis, inner * p)),
                    Sizing::Grow(_) if !along && !wraps => {
                        set(&mut c.rect, axis, clamp(&c.style, axis, inner));
                    }
                    Sizing::Fit if !along && !wraps && aligned(&c.style) == Align::Stretch => {
                        set(&mut c.rect, axis, clamp(&c.style, axis, inner));
                    }
                    Sizing::Grow(w) if along && w > 0.0 => weight += w,
                    // Shrinkable content stays within the parent, so text wraps.
                    Sizing::Fit if !along && shrinks => {
                        let w = get(c.rect, axis).min(inner).max(c.min_w);
                        set(&mut c.rect, axis, w);
                    }
                    _ => {}
                }
                if !matches!(sizing, Sizing::Grow(w) if along && w > 0.0) {
                    fixed += get(c.rect, axis);
                }
                count += 1;
                child = c.next;
            }
            if wraps {
                match axis {
                    Axis::X => self.break_lines(i, inner),
                    Axis::Y => self.stretch_lines(i),
                }
                continue;
            }
            if !along {
                continue;
            }
            let gaps = gap * count.saturating_sub(1) as f32;
            if weight > 0.0 {
                self.share(i, axis, inner - fixed - gaps, weight);
            }
            // Horizontal scrollers let content overflow.
            if axis == Axis::X && !self.nodes[i].style.clip {
                self.shrink_overflow(i, inner - gaps);
            }
        }
    }

    /// Distributes `avail` by weight among node `i`'s growing children.
    ///
    /// Minimum wins over maximum. A round freezes only the children below
    /// minimum if the total violation is positive, else only those above maximum. Freezing both
    /// at once would lose the space freed by the latter.
    fn share(&mut self, i: usize, axis: Axis, mut avail: f32, mut weight: f32) {
        let floor = |c: &Node| {
            if axis == Axis::X && c.shrink {
                c.min_w
            } else {
                get(c.rect, axis)
            }
        };
        let bounded = |c: &Node, target: f32| target.min(limits(&c.style, axis).1).max(floor(c));
        while weight > 0.0 {
            let share = avail / weight;
            let mut excess = 0.0f32;
            let mut child = self.nodes[i].first;
            while child != NONE {
                let c = &self.nodes[child as usize];
                if let Some(w) = grower(c, axis) {
                    excess += bounded(c, share * w) - share * w;
                }
                child = c.next;
            }
            if excess == 0.0 {
                break;
            }
            let mut child = self.nodes[i].first;
            while child != NONE {
                let c = &mut self.nodes[child as usize];
                if let Some(w) = grower(c, axis) {
                    let size = bounded(c, share * w);
                    let violation = size - share * w;
                    if (excess > 0.0 && violation > 0.0) || (excess < 0.0 && violation < 0.0) {
                        c.frozen = true;
                        set(&mut c.rect, axis, size);
                        (avail, weight) = (avail - size, weight - w);
                    }
                }
                child = c.next;
            }
        }
        if weight <= 0.0 {
            return;
        }
        let share = avail.max(0.0) / weight;
        let mut child = self.nodes[i].first;
        while child != NONE {
            let c = &mut self.nodes[child as usize];
            if let Some(w) = grower(c, axis) {
                set(&mut c.rect, axis, clamp(&c.style, axis, share * w));
            }
            child = c.next;
        }
    }

    /// Narrows shrinkable content-width children to fit `avail`, down to their minimum.
    ///
    /// Lower [`Style::layout_priority`] goes first; within a level, in proportion to slack.
    fn shrink_overflow(&mut self, i: usize, avail: f32) {
        let shrinkable = |c: &Node| c.shrink && c.style.width == Sizing::Fit && !c.detached();
        let mut used = 0.0f32;
        let mut child = self.nodes[i].first;
        while child != NONE {
            let c = &self.nodes[child as usize];
            if !c.detached() {
                used += c.rect.w;
            }
            child = c.next;
        }
        let mut over = used - avail;
        let mut done = f32::NEG_INFINITY;
        while over > 0.0 {
            let (mut level, mut slack) = (f32::INFINITY, 0.0f32);
            let mut child = self.nodes[i].first;
            while child != NONE {
                let c = &self.nodes[child as usize];
                let priority = c.style.layout_priority;
                if shrinkable(c) && priority > done {
                    let room = (c.rect.w - c.min_w).max(0.0);
                    if priority < level {
                        (level, slack) = (priority, room);
                    } else if priority == level {
                        slack += room;
                    }
                }
                child = c.next;
            }
            if level.is_infinite() {
                return;
            }
            done = level;
            if slack <= 0.0 {
                continue;
            }
            let k = (over / slack).min(1.0);
            let mut child = self.nodes[i].first;
            while child != NONE {
                let c = &mut self.nodes[child as usize];
                if shrinkable(c) && c.style.layout_priority == level {
                    c.rect.w -= (c.rect.w - c.min_w).max(0.0) * k;
                }
                child = c.next;
            }
            over -= slack * k;
        }
    }

    /// Breaks node `i`'s children into lines and sizes widths within `inner`.
    ///
    /// Grid columns are equal, fixed in number or as many as fit. Otherwise children keep width
    /// and growing ones share each line's free space.
    fn break_lines(&mut self, i: usize, inner: f32) {
        let style = self.nodes[i].style;
        let gap = style.gaps().0;
        if style.column_min > 0.0 || style.columns > 0 {
            let columns = match style.columns {
                0 => (((inner + gap) / (style.column_min + gap)).floor() as u32).max(1),
                fixed => fixed,
            };
            let width = ((inner - gap * (columns - 1) as f32) / columns as f32).max(0.0);
            // Wrap when the remaining columns are too few.
            let (mut child, mut column, mut line) = (self.nodes[i].first, 0, 0);
            while child != NONE {
                let c = &mut self.nodes[child as usize];
                if !c.detached() {
                    let span = c.style.col_span.clamp(1, columns);
                    if column + span > columns {
                        (column, line) = (0, line + 1);
                    }
                    let spanned = width * span as f32 + gap * (span - 1) as f32;
                    (c.rect.w, c.line) = (clamp(&c.style, Axis::X, spanned), line);
                    column += span;
                }
                child = c.next;
            }
            return;
        }
        let (mut start, mut used, mut weight, mut line) = (NONE, 0.0f32, 0.0f32, 0u32);
        let mut child = self.nodes[i].first;
        while child != NONE {
            let c = &mut self.nodes[child as usize];
            let next = c.next;
            if c.detached() {
                child = next;
                continue;
            }
            if c.shrink {
                c.rect.w = c.rect.w.min(inner).max(c.min_w);
            }
            let w = c.rect.w;
            if start != NONE && used + gap + w > inner + 0.5 {
                self.share_line(start, child, inner - used, weight);
                (start, used, weight, line) = (NONE, 0.0, 0.0, line + 1);
            }
            let c = &mut self.nodes[child as usize];
            c.line = line;
            if let Sizing::Grow(g) = c.style.width {
                weight += g;
            }
            used += if start == NONE { w } else { gap + w };
            if start == NONE {
                start = child;
            }
            child = next;
        }
        if start != NONE {
            self.share_line(start, NONE, inner - used, weight);
        }
    }

    /// Shares `free` among growing children in `start..end`.
    fn share_line(&mut self, start: u32, end: u32, free: f32, weight: f32) {
        if weight <= 0.0 || free <= 0.0 {
            return;
        }
        let mut child = start;
        while child != end && child != NONE {
            let c = &mut self.nodes[child as usize];
            if let Sizing::Grow(g) = c.style.width
                && !c.detached()
            {
                c.rect.w = clamp(&c.style, Axis::X, c.rect.w + free * g / weight);
            }
            child = c.next;
        }
    }

    fn stretch_lines(&mut self, i: usize) {
        let cross = self.nodes[i].style.cross;
        let mut start = self.nodes[i].first;
        while start != NONE {
            let (end, _, height, _) = self.line_from(start);
            let mut child = start;
            while child != end {
                let c = &mut self.nodes[child as usize];
                let stretched = match c.style.height {
                    Sizing::Grow(_) => true,
                    Sizing::Fit => c.style.align_self.unwrap_or(cross) == Align::Stretch,
                    _ => false,
                };
                if stretched && !c.detached() {
                    c.rect.h = clamp(&c.style, Axis::Y, height);
                }
                child = c.next;
            }
            start = end;
        }
    }

    /// Measures the line starting at `start`.
    ///
    /// Returns the next line's first child (or [`NONE`]), width with gaps, height and child count.
    fn line_from(&self, start: u32) -> (u32, f32, f32, u32) {
        let (gap, _) = self.nodes[self.nodes[start as usize].parent as usize].style.gaps();
        let (mut width, mut height, mut line, mut count) = (0.0f32, 0.0f32, None, 0u32);
        let mut child = start;
        while child != NONE {
            let c = &self.nodes[child as usize];
            if !c.detached() {
                match line {
                    None => line = Some(c.line),
                    Some(l) if l != c.line => break,
                    Some(_) => width += gap,
                }
                (width, height) = (width + c.rect.w, height.max(c.rect.h));
                count += 1;
            }
            child = c.next;
        }
        (child, width, height, count)
    }

    fn place_lines(&mut self, i: usize) {
        let node = &self.nodes[i];
        let (style, rect) = (node.style, node.rect);
        let x0 = rect.x + style.padding.left;
        let inner = (rect.w - style.padding.left - style.padding.right).max(0.0);
        let window = self.nodes[0].rect;
        let (gap_x, gap_y) = style.gaps();
        let mut y = rect.y + style.padding.top;
        let mut widest = 0.0f32;
        let mut start = self.nodes[i].first;
        while start != NONE {
            let (end, width, height, count) = self.line_from(start);
            let free = (inner - width).max(0.0);
            let extra = spread(style.main, free, count);
            let mut x = x0 + offset(style.main, free, count);
            let mut child = start;
            while child != end {
                let c = &mut self.nodes[child as usize];
                if let Some(place) = c.float {
                    (c.rect.x, c.rect.y) = float_origin(place, c.rect, c.style.offset, window);
                } else if let Some(pin) = c.pin {
                    (c.rect.x, c.rect.y) = pin.origin(rect, c.rect);
                } else {
                    let align = c.style.align_self.unwrap_or(style.cross);
                    let down = offset(align, (height - c.rect.h).max(0.0), 1);
                    let (dx, dy) = c.style.offset;
                    (c.rect.x, c.rect.y) = (x + dx, y + down + dy);
                    x += c.rect.w + gap_x + extra;
                }
                child = c.next;
            }
            widest = widest.max(width);
            y += height + gap_y;
            start = end;
        }
        self.nodes[i].extent = widest;
    }

    fn place(&mut self) {
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if node.first == NONE {
                continue;
            }
            if node.wraps() {
                self.place_lines(i);
                continue;
            }
            let style = node.style;
            let rect = node.rect;
            let (inner_x, inner_y) = (rect.x + style.padding.left, rect.y + style.padding.top);
            let inner_w = (rect.w - style.padding.left - style.padding.right).max(0.0);
            let inner_h = (rect.h - style.padding.top - style.padding.bottom).max(0.0);
            let Some(main) = main_axis(style.direction) else {
                let window = self.nodes[0].rect;
                let mut child = node.first;
                while child != NONE {
                    let c = &mut self.nodes[child as usize];
                    (c.rect.x, c.rect.y) = if let Some(place) = c.float {
                        float_origin(place, c.rect, c.style.offset, window)
                    } else if let Some(pin) = c.pin {
                        pin.origin(rect, c.rect)
                    } else {
                        let across = c.style.justify_self.unwrap_or(style.main);
                        let down = c.style.align_self.unwrap_or(style.cross);
                        let (dx, dy) = c.style.offset;
                        (
                            inner_x + offset(across, (inner_w - c.rect.w).max(0.0), 1) + dx,
                            inner_y + offset(down, (inner_h - c.rect.h).max(0.0), 1) + dy,
                        )
                    };
                    child = c.next;
                }
                continue;
            };
            let cross = if main == Axis::X { Axis::Y } else { Axis::X };
            let (main_start, main_len) = if main == Axis::X {
                (inner_x, inner_w)
            } else {
                (inner_y, inner_h)
            };
            let (cross_start, cross_len) = if main == Axis::X {
                (inner_y, inner_h)
            } else {
                (inner_x, inner_w)
            };

            let (mut used, mut count) = (0.0f32, 0u32);
            let mut child = node.first;
            while child != NONE {
                let c = &self.nodes[child as usize];
                if !c.detached() {
                    (used, count) = (used + get(c.rect, main), count + 1);
                }
                child = c.next;
            }
            used += style.main_gap() * count.saturating_sub(1) as f32;
            let free = (main_len - used).max(0.0);
            let extra = spread(style.main, free, count);
            let mut cursor = main_start + offset(style.main, free, count) - node.scroll;
            self.nodes[i].extent = used;
            // Baseline row: align to the lowest baseline.
            let mut lowest = 0.0f32;
            if main == Axis::X {
                let mut child = self.nodes[i].first;
                while child != NONE {
                    let c = &self.nodes[child as usize];
                    let aligned = c.style.align_self.unwrap_or(style.cross) == Align::Baseline;
                    if aligned && !c.detached() {
                        lowest = lowest.max(self.baseline_of(child));
                    }
                    child = c.next;
                }
            }

            let window = self.nodes[0].rect;
            let mut child = self.nodes[i].first;
            while child != NONE {
                let c = &mut self.nodes[child as usize];
                if let Some(place) = c.float {
                    (c.rect.x, c.rect.y) = float_origin(place, c.rect, c.style.offset, window);
                    child = c.next;
                    continue;
                }
                if let Some(pin) = c.pin {
                    (c.rect.x, c.rect.y) = pin.origin(rect, c.rect);
                    child = c.next;
                    continue;
                }
                let size = get(c.rect, main);
                let cross_size = get(c.rect, cross);
                let align = c.style.align_self.unwrap_or(style.cross);
                let at = if align == Align::Baseline && main == Axis::X {
                    cross_start + lowest - self.baseline_of(child)
                } else {
                    cross_start + offset(align, (cross_len - cross_size).max(0.0), 1)
                };
                let c = &mut self.nodes[child as usize];
                // Offset moves only the drawing, not the space taken.
                let (dx, dy) = c.style.offset;
                match main {
                    Axis::X => (c.rect.x, c.rect.y) = (cursor + dx, at + dy),
                    Axis::Y => (c.rect.x, c.rect.y) = (at + dx, cursor + dy),
                }
                cursor += size + style.main_gap() + extra;
                child = c.next;
            }
        }
    }
}

/// Float origin kept inside the window, then moved by `(dx, dy)`; only the size of `rect` is
/// used.
fn float_origin(place: Place, rect: Rect, (dx, dy): (f32, f32), window: Rect) -> (f32, f32) {
    let (w, h) = (rect.w, rect.h);
    let (x, y) = match place {
        Place::Fill => return (window.x + dx, window.y + dy),
        Place::Edge(side) => {
            let (x, y) = match side {
                Side::Right => (window.x + window.w - w, window.y),
                Side::Bottom => (window.x, window.y + window.h - h),
                Side::Left | Side::Top => (window.x, window.y),
            };
            return (x + dx, y + dy);
        }
        Place::At(x, y) => (x, y),
        Place::Center => (
            window.x + (window.w - w) / 2.0,
            window.y + (window.h - h) / 2.0,
        ),
        Place::Below(anchor) => beside(anchor, Side::Bottom, Align::Start, (w, h), window),
        Place::Anchored {
            anchor,
            side,
            align,
        } => beside(anchor, side, align, (w, h), window),
    };
    let clamp = |v: f32, len: f32, start: f32, size: f32| {
        v.min(start + size - FLOAT_GAP - len).max(start + FLOAT_GAP)
    };
    (
        clamp(x, w, window.x, window.w) + dx,
        clamp(y, h, window.y, window.h) + dy,
    )
}

/// Origin of a float `(w, h)` on `side` of `anchor`, or on the opposite side when only that one
/// has room in `window`.
fn beside(anchor: Rect, side: Side, align: Align, (w, h): (f32, f32), window: Rect) -> (f32, f32) {
    // Along the side: from the anchor's start `from`, `len` long, for a float `size` long.
    let along = |from: f32, len: f32, size: f32| match align {
        Align::Center => from + (len - size) / 2.0,
        Align::End => from + len - size,
        _ => from,
    };
    // Across it: `before` the anchor's start if asked and there is room, or after its end.
    let across = |start: f32, end: f32, size: f32, (low, high): (f32, f32), before: bool| {
        let (ahead, behind) = (start - FLOAT_GAP - size, end + FLOAT_GAP);
        let fits_ahead = ahead >= low + FLOAT_GAP;
        let fits_behind = behind + size <= high - FLOAT_GAP;
        match before {
            true if fits_ahead || !fits_behind => ahead,
            false if !fits_behind && fits_ahead => ahead,
            _ => behind,
        }
    };
    match side {
        Side::Top | Side::Bottom => {
            let rows = (window.y, window.bottom());
            let y = across(anchor.y, anchor.bottom(), h, rows, side == Side::Top);
            (along(anchor.x, anchor.w, w), y)
        }
        Side::Left | Side::Right => {
            let columns = (window.x, window.right());
            let x = across(anchor.x, anchor.right(), w, columns, side == Side::Left);
            (x, along(anchor.y, anchor.h, h))
        }
    }
}

fn limits(style: &Style, axis: Axis) -> (f32, f32) {
    match axis {
        Axis::X => (style.min_width, style.max_width),
        Axis::Y => (style.min_height, style.max_height),
    }
}

/// The minimum wins.
fn clamp(style: &Style, axis: Axis, v: f32) -> f32 {
    let (lo, hi) = limits(style, axis);
    v.min(hi).max(lo)
}

fn grower(node: &Node, axis: Axis) -> Option<f32> {
    match sizing_of(node, axis) {
        Sizing::Grow(w) if w > 0.0 && !node.frozen && !node.detached() => Some(w),
        _ => None,
    }
}

fn sizing_of(node: &Node, axis: Axis) -> Sizing {
    match axis {
        Axis::X => node.style.width,
        Axis::Y => node.style.height,
    }
}

/// `None` for a stack, where both axes behave as cross axes.
fn main_axis(direction: Direction) -> Option<Axis> {
    match direction {
        Direction::Row => Some(Axis::X),
        Direction::Column => Some(Axis::Y),
        Direction::Stack => None,
    }
}

/// Start offset for `free` space among `count` children.
fn offset(align: Align, free: f32, count: u32) -> f32 {
    match align {
        Align::Start | Align::Between | Align::Stretch | Align::Baseline => 0.0,
        Align::Center => free / 2.0,
        Align::End => free,
        // Half on each side of each child.
        Align::Around => free / (2 * count.max(1)) as f32,
        Align::Evenly => free / (count + 1) as f32,
    }
}

/// Extra distance between children when spreading `free`.
fn spread(align: Align, free: f32, count: u32) -> f32 {
    match align {
        Align::Between if count > 1 => free / (count - 1) as f32,
        Align::Around if count > 0 => free / count as f32,
        Align::Evenly => free / (count + 1) as f32,
        _ => 0.0,
    }
}

fn get(rect: Rect, axis: Axis) -> f32 {
    match axis {
        Axis::X => rect.w,
        Axis::Y => rect.h,
    }
}

fn set(rect: &mut Rect, axis: Axis, value: f32) {
    match axis {
        Axis::X => rect.w = value,
        Axis::Y => rect.h = value,
    }
}

#[cfg(test)]
mod tests;
