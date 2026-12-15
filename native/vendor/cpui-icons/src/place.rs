//! Placing an icon on the physical pixel grid, so that its straight lines are sharp.

use crate::{IconName, MAX_SHAPES};

/// Where and how large to draw an icon for its straight lines to fall on whole physical pixels.
///
/// Returned by [`IconName::placement`]. The icon's shape and stroke width stay as they are: only
/// its position, and its size by at most 2% (a pixel at most), change. It is for an icon drawn
/// upright: the lines of a turned one fall off the pixel grid.
///
/// # Examples
///
/// An app that draws an icon itself, at a logical position `at` and size `size` on a display of
/// `scale`, puts its corner on a whole physical pixel first, then draws grid point `p` at the
/// corner plus `offset` plus `p * side / GRID`.
///
/// ```
/// use cpui_icons::{GRID, IconName, STROKE_WIDTH};
///
/// let (scale, at, size) = (1.25, (10.0f32, 6.0f32), 16.0f32);
/// // The icon's square, in physical pixels, with its corner on a whole one.
/// let corner = ((at.0 * scale).round(), (at.1 * scale).round());
/// let side = (size * scale).round();
/// let width = STROKE_WIDTH * side / GRID;
///
/// let place = IconName::Minus.placement(side, width);
/// // The minus is the line at grid height 12; one edge of it is on a whole pixel.
/// let y = corner.1 + place.offset.1 + 12.0 * place.side / GRID;
/// let sharp = |edge: f32| (edge - edge.round()).abs() < 1e-3;
/// assert!(sharp(y - width / 2.0) || sharp(y + width / 2.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Placement {
    /// The side to draw the icon's square at, in physical pixels: the `side` asked for, or up to
    /// 2% and a pixel more or less.
    pub side: f32,
    /// How far to move the icon's top left corner from where it is, in physical pixels.
    pub offset: (f32, f32),
}

impl IconName {
    /// Returns where and how large to draw the icon, `side` physical pixels across from its top
    /// left corner, which is on a whole pixel, with strokes `width` physical pixels wide at that side, so that
    /// its straight lines fall on whole pixels as far as they can.
    ///
    /// Without it, the lines of an icon straddle two pixels where its place or size falls
    /// between them, and look soft, most at scales such as 100% and 125%. The move is at most
    /// half a pixel, the size changes by at most 2% and a pixel, and what is drawn stays inside
    /// the icon's square. `Ui::icon` draws its icons as this says.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_icons::{GRID, IconName, STROKE_WIDTH};
    ///
    /// let side = 14.0;
    /// let place = IconName::Plus.placement(side, STROKE_WIDTH * side / GRID);
    /// assert!((place.side - side).abs() <= 1.0);
    /// assert!(place.offset.0.abs() <= 1.0 && place.offset.1.abs() <= 1.0);
    /// ```
    #[must_use]
    pub fn placement(self, side: f32, width: f32) -> Placement {
        let (size, offset) = fit(&self.shapes(), side, width);
        Placement {
            side: size * side,
            offset,
        }
    }
}

/// Rounding for the values here, which are small enough for an `i32`, without `std`.
pub(crate) trait Pixels {
    fn floor_px(self) -> f32;
    fn ceil_px(self) -> f32;
    fn round_px(self) -> f32;
}

impl Pixels for f32 {
    fn floor_px(self) -> f32 {
        let whole = self as i32 as f32;
        if whole > self { whole - 1.0 } else { whole }
    }

    fn ceil_px(self) -> f32 {
        let whole = self as i32 as f32;
        if whole < self { whole + 1.0 } else { whole }
    }

    /// To the nearest, halves away from zero.
    fn round_px(self) -> f32 {
        if self < 0.0 {
            (self - 0.5).ceil_px()
        } else {
            (self + 0.5).floor_px()
        }
    }
}

/// The sizes an icon may take to put more of its edges on whole pixels, the nearest first.
const SIZES: &[f32] = &[1.0, 0.99, 1.01, 0.98, 1.02];

/// A straight line of an icon along one axis: where on the icon grid, and how long.
type Stem = (f32, f32);

/// The stems of an icon across one axis.
#[derive(Clone, Copy)]
struct Stems {
    items: [Stem; MAX_SHAPES],
    len: usize,
}

impl Stems {
    fn push(&mut self, stem: Stem) {
        if let Some(slot) = self.items.get_mut(self.len) {
            *slot = stem;
            self.len += 1;
        }
    }

    /// The move of at most half a pixel, within `room`, that leaves strokes `width` wide on
    /// these stems least blurred, `unit` physical pixels to a grid unit from a whole pixel, and
    /// the blur left.
    fn place(&self, unit: f32, width: f32, room: (f32, f32)) -> (f32, f32) {
        let stems = &self.items[..self.len];
        // How much of a pixel the two edges of a stroke leave partly covered.
        let blur = |at: f32| {
            let part = |edge: f32| (edge - edge.floor_px()) * (edge.ceil_px() - edge);
            part(at - width / 2.0) + part(at + width / 2.0)
        };
        let left = |by: f32| -> f32 {
            let each = stems.iter().map(|&(at, length)| length * blur(at * unit + by));
            each.sum()
        };
        // The least is where an edge comes onto a whole pixel, so only those moves are tried.
        let mut best = (0.0f32, left(0.0));
        for &(at, _) in stems {
            for edge in [at * unit - width / 2.0, at * unit + width / 2.0] {
                let by = edge.round_px() - edge;
                if by < room.0 || by > room.1 {
                    continue;
                }
                let blurred = left(by);
                let nearer = blurred < best.1 + 1e-3 && by.abs() < best.0.abs();
                if blurred < best.1 - 1e-3 || nearer {
                    best = (by, blurred);
                }
            }
        }
        best
    }
}

/// The size and the move, in physical pixels, that put most of the straight edges of `shapes`,
/// drawn `side` physical pixels across from a whole pixel, on whole pixels.
fn fit(shapes: &crate::Shapes, side: f32, width: f32) -> (f32, (f32, f32)) {
    let none = Stems {
        items: [(0.0, 0.0); MAX_SHAPES],
        len: 0,
    };
    let [mut across, mut down] = [none; 2];
    let mut dots = [none; 2];
    // How far its shapes reach on the grid, across and down; a curve taken for its circle.
    let mut reach = [(f32::MAX, f32::MIN); 2];
    let mut extend = |x: f32, y: f32| {
        for (axis, v) in reach.iter_mut().zip([x, y]) {
            *axis = (axis.0.min(v), axis.1.max(v));
        }
    };
    for shape in shapes {
        match *shape {
            crate::Shape::Line { from, to } => {
                extend(from.0, from.1);
                extend(to.0, to.1);
                // Curves meet the grid only where they turn: the straight lines decide.
                if from.0 == to.0 {
                    across.push((from.0, (to.1 - from.1).abs()));
                }
                if from.1 == to.1 {
                    down.push((from.1, (to.0 - from.0).abs()));
                }
            }
            // A dot of a pixel or so, which spreads thinly over several unless centered on one.
            crate::Shape::Circle { center, radius }
                if (width * crate::GRID / side + 2.0 * radius) * side <= 1.5 * crate::GRID =>
            {
                extend(center.0, center.1);
                dots[0].push((center.0, 1.0));
                dots[1].push((center.1, 1.0));
            }
            crate::Shape::Circle { center, radius } | crate::Shape::Arc { center, radius, .. } => {
                extend(center.0 - radius, center.1 - radius);
                extend(center.0 + radius, center.1 + radius);
            }
        }
    }
    // An axis without straight lines goes by such dots, centered as a line a pixel wide is.
    let mut widths = [width; 2];
    for ((stems, dots), width) in [&mut across, &mut down].into_iter().zip(dots).zip(&mut widths) {
        if stems.len == 0 && dots.len > 0 {
            (*stems, *width) = (dots, 1.0);
        }
    }
    let mut best = (1.0, (0.0, 0.0), f32::MAX);
    // No more than a pixel larger or smaller, whatever its size.
    for size in SIZES.iter().copied().filter(|s| (s - 1.0).abs() * side <= 1.0) {
        let unit = size * side / crate::GRID;
        // Sized about its middle.
        let inset = (1.0 - size) * side / 2.0;
        let place = |stems: &Stems, (from, to): (f32, f32), wide: f32| {
            let mut moved = *stems;
            for stem in &mut moved.items[..moved.len] {
                stem.0 += inset / unit;
            }
            // What is drawn stays in the icon's square, its strokes, `width` at `side`, growing
            // with its size as they do on the grid.
            let half = width * crate::GRID / side / 2.0;
            let low = -((from - half) * unit + inset);
            let high = side - ((to + half) * unit + inset);
            moved.place(unit, wide, (low.min(0.0), high.max(0.0)))
        };
        let (x, blur_x) = place(&across, reach[0], widths[0]);
        let (y, blur_y) = place(&down, reach[1], widths[1]);
        // Another size has to be worth it.
        if blur_x + blur_y < best.2 * 0.9 {
            best = (size, (x + inset, y + inset), blur_x + blur_y);
        }
    }
    (best.0, best.1)
}
