//! Drop areas that media register while drawing, and the geometry that turns
//! a pointer into a zone. Areas are read on the next frame, like every other
//! hit test that depends on layout.

use cpui::Rect;
use noteboard_document::SemanticAnchor;

/// What releasing at a point would land on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Zone {
    /// A grid cell or carousel page, addressed by its `imageSlot`.
    Cell { slot: SemanticAnchor, filled: bool },
    /// The seam between two grid cells. A new cell takes `index`.
    Gap { collection: SemanticAnchor, index: usize },
    /// A new grid row, or a carousel page after the given last page.
    Append { collection: SemanticAnchor, last_page: Option<usize> },
    /// A standalone image: its center or one of its edge bands.
    Photo { image: SemanticAnchor, part: Part },
    /// Before or after a block.
    Boundary { at: SemanticAnchor, after: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

/// A zone and the rectangle its feedback occupies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hit {
    pub zone: Zone,
    pub rect: Rect,
    /// Where the receiving row starts. A footer previews the action, but
    /// the new page or row can start elsewhere.
    pub top: f32,
}

#[derive(Clone, Debug)]
enum Area {
    Cell { slot: SemanticAnchor, filled: bool, grid: bool },
    Photo(SemanticAnchor),
    Append { collection: SemanticAnchor, last_page: Option<usize>, top: f32 },
}

/// How far the held zone's band reaches past its normal edge, so a pointer
/// resting on a boundary doesn't flip between two targets.
const STICK: f32 = 8.0;
/// Half of the grid gap: a grid cell also owns the seam beside it.
const SEAM: f32 = 6.0;

#[derive(Default)]
pub(crate) struct Zones {
    areas: Vec<(Area, Rect)>,
    pub(super) hover: super::hover::Hover,
}

impl Zones {
    pub(super) fn destination(&self, target: &noteboard_document::PlaceTarget) -> Option<(Rect, f32)> {
        use noteboard_document::PlaceTarget;
        self.areas.iter().rev().find_map(|(area, r)| match (area, target) {
            (Area::Cell { slot, .. }, PlaceTarget::Cell { slot: at, .. }) if slot == at => Some((*r, r.y)),
            (Area::Photo(image), PlaceTarget::Image { image: at, .. }) if image == at => Some((*r, r.y)),
            (Area::Append { collection, top, .. }, PlaceTarget::Append { collection: at })
                if collection == at => Some((*r, *top)),
            _ => None,
        })
    }

    pub(crate) fn clear(&mut self) {
        self.areas.clear();
        self.hover.clear_areas();
    }

    pub(crate) fn cell(&mut self, slot: SemanticAnchor, filled: bool, grid: bool, rect: Rect) {
        self.push(Area::Cell { slot, filled, grid }, rect);
    }

    pub(crate) fn photo(&mut self, image: SemanticAnchor, rect: Rect) {
        self.push(Area::Photo(image), rect);
    }

    pub(crate) fn append(&mut self, collection: SemanticAnchor, last_page: Option<usize>, rect: Rect, top: f32) {
        self.push(Area::Append { collection, last_page, top }, rect);
    }

    fn push(&mut self, area: Area, rect: Rect) {
        if rect.w > 0. && rect.h > 0. {
            self.areas.push((area, rect));
        }
    }

    /// The media zone under `point`. `held` is the zone chosen on the
    /// previous frame; its band is widened so the choice is stable.
    pub(crate) fn hit(&self, point: (f32, f32), held: Option<&Zone>) -> Option<Hit> {
        // In a compressed grid a 6px seam can reach into the next cell.
        // Prefer actual media bounds, then the topmost seam.
        let mut seam = None;
        self.areas.iter().rev().find_map(|(area, rect)| match area {
            Area::Cell { slot, filled, grid } => {
                let hit = cell(slot, *filled, *grid, *rect, point, held)?;
                if contains(*rect, point) {
                    Some(hit)
                } else {
                    seam.get_or_insert(hit);
                    None
                }
            }
            Area::Photo(image) => photo(image, *rect, point, held),
            Area::Append { collection, last_page, top } => contains(*rect, point).then(|| Hit {
                zone: Zone::Append { collection: collection.clone(), last_page: *last_page },
                rect: *rect,
                top: *top,
            }),
        }).or(seam)
    }
}

fn contains(rect: Rect, (x, y): (f32, f32)) -> bool {
    rect.x <= x && x < rect.right() && rect.y <= y && y < rect.bottom()
}

fn cell(
    slot: &SemanticAnchor,
    filled: bool,
    grid: bool,
    rect: Rect,
    point: (f32, f32),
    held: Option<&Zone>,
) -> Option<Hit> {
    let reach = if grid { SEAM } else { 0. };
    if !contains(Rect::new(rect.x - reach, rect.y, rect.w + reach * 2., rect.h), point) {
        return None;
    }
    let whole = Hit { zone: Zone::Cell { slot: slot.clone(), filled }, rect, top: rect.y };
    // Only a filled grid cell has seams: inserting before an empty cell
    // would just push the empty cell along.
    let (Some((&index, parent)), true, true) = (slot.path.split_last(), grid, filled) else {
        return Some(whole);
    };
    let collection = SemanticAnchor { path: parent.to_vec(), ..slot.clone() };
    let mut band = (rect.w * 0.18).clamp(12., 40.);
    if let Some(Zone::Gap { collection: c, index: i }) = held
        && *c == collection
        && (*i == index || *i == index + 1)
    {
        band += STICK;
    } else if held == Some(&whole.zone) {
        band = (band - STICK).max(0.);
    }
    // Reserve the middle third even when a held seam expands on a narrow cell.
    let band = band.min(rect.w / 3.);
    let (x, _) = point;
    let gap = |index: usize, x: f32| Hit {
        zone: Zone::Gap { collection: collection.clone(), index },
        top: rect.y,
        rect: Rect::new(x - 2., rect.y, 4., rect.h),
    };
    Some(if x < rect.x + band {
        gap(index, rect.x - SEAM)
    } else if x >= rect.right() - band {
        gap(index + 1, rect.right() + SEAM)
    } else {
        whole
    })
}

fn photo(image: &SemanticAnchor, rect: Rect, point: (f32, f32), held: Option<&Zone>) -> Option<Hit> {
    if !contains(rect, point) {
        return None;
    }
    let horizontal = (rect.w * 0.2).clamp(16., 72.);
    let vertical = (rect.h * 0.2).clamp(12., 56.);
    let held = match held {
        Some(Zone::Photo { image: at, part }) if at == image => Some(*part),
        _ => None,
    };
    let band = |part: Part, size: f32, extent: f32| {
        let width = match held {
            Some(Part::Center) => (size - STICK).max(0.),
            Some(other) if other == part => size + STICK,
            _ => size,
        };
        width.min(extent / 3.)
    };
    let (x, y) = point;
    // The nearest edge wins at a corner, measured against its own band.
    let part = [
        (Part::Left, x - rect.x, band(Part::Left, horizontal, rect.w)),
        (Part::Right, rect.right() - x, band(Part::Right, horizontal, rect.w)),
        (Part::Top, y - rect.y, band(Part::Top, vertical, rect.h)),
        (Part::Bottom, rect.bottom() - y, band(Part::Bottom, vertical, rect.h)),
    ]
    .into_iter()
    .filter(|&(_, distance, band)| distance < band)
    .min_by(|a, b| (a.1 / a.2).total_cmp(&(b.1 / b.2)))
    .map_or(Part::Center, |(part, ..)| part);
    let half = rect.w * 0.5;
    let feedback = match part {
        Part::Center => rect,
        Part::Left => Rect::new(rect.x, rect.y, half, rect.h),
        Part::Right => Rect::new(rect.x + half, rect.y, half, rect.h),
        Part::Top => Rect::new(rect.x, rect.y - 1., rect.w, 2.),
        Part::Bottom => Rect::new(rect.x, rect.bottom() - 1., rect.w, 2.),
    };
    let top = if part == Part::Bottom { rect.bottom() } else { rect.y };
    Some(Hit { zone: Zone::Photo { image: image.clone(), part }, rect: feedback, top })
}

/// Where a block boundary falls among `entries` (top to bottom, with a flag
/// for list items). A point in a block's upper half lands before it, in its
/// lower half after it, so a drop inside wrapped prose snaps to the whole
/// paragraph. Returns the block, the side, and a 2px line across `lane`.
pub(in crate::rich) fn boundary(
    mut entries: Vec<(SemanticAnchor, Rect, bool)>,
    lane: Rect,
    viewport: Rect,
    (_, y): (f32, f32),
) -> Option<(SemanticAnchor, bool, Rect)> {
    if viewport.h < 2.0 {
        return None;
    }
    entries.retain(|(_, rect, _)| viewport.intersect(*rect).h > 0.0);
    entries.sort_by(|(a, left, _), (b, right, _)| {
        left.y.total_cmp(&right.y).then_with(|| a.path.len().cmp(&b.path.len()))
    });
    let midpoint = |index: usize| {
        let (at, rect, _) = &entries[index];
        let bottom = entries
            .get(index + 1)
            .filter(|(next, _, _)| {
                next.block_index == at.block_index && next.path.starts_with(&at.path)
            })
            .map_or(rect.y + rect.h, |(_, next, _)| (rect.y + rect.h).min(next.y));
        (rect.y + bottom) * 0.5
    };
    let next = (0..entries.len()).find(|&index| y < midpoint(index));
    let (index, after) = match next {
        Some(index)
            if index > 0
                && entries[index - 1].2
                && y < entries[index].1.y
                && (entries[index].0.block_index != entries[index - 1].0.block_index
                    || !entries[index].0.path.starts_with(&entries[index - 1].0.path)) =>
        {
            (index - 1, true)
        }
        Some(index) => (index, false),
        None => (entries.len().checked_sub(1)?, true),
    };
    let (at, bounds, _) = &entries[index];
    let edge = (bounds.y + if after { bounds.h } else { 0.0 })
        .clamp(viewport.y, viewport.y + viewport.h - 2.0);
    Some((at.clone(), after, Rect::new(lane.x, edge, lane.w, 2.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(block_index: usize, path: &[usize]) -> SemanticAnchor {
        SemanticAnchor { block_index, path: path.to_vec(), byte_in_value: 0 }
    }

    fn grid() -> Zones {
        let mut zones = Zones::default();
        // Two 200×150 cells with a 12px gap; the second is empty.
        zones.cell(at(1, &[0]), true, true, Rect::new(0., 0., 200., 150.));
        zones.cell(at(1, &[1]), false, true, Rect::new(212., 0., 200., 150.));
        zones.append(at(1, &[]), None, Rect::new(0., 150., 412., 32.), 150.);
        zones
    }

    #[test]
    fn grid_cells_split_into_seams_and_centers() {
        let zones = grid();
        let zone = |x, y| zones.hit((x, y), None).map(|hit| hit.zone);
        let gap = |index| Some(Zone::Gap { collection: at(1, &[]), index });
        assert_eq!(zone(100., 75.), Some(Zone::Cell { slot: at(1, &[0]), filled: true }));
        assert_eq!(zone(5., 75.), gap(0));
        assert_eq!(zone(195., 75.), gap(1));
        // The seam between cells belongs to the filled cell beside it.
        assert_eq!(zone(204., 75.), gap(1));
        // An empty cell is one target, edge to edge.
        assert_eq!(zone(214., 75.), Some(Zone::Cell { slot: at(1, &[1]), filled: false }));
        assert_eq!(zone(405., 75.), Some(Zone::Cell { slot: at(1, &[1]), filled: false }));
        assert_eq!(zone(30., 160.), Some(Zone::Append { collection: at(1, &[]), last_page: None }));
        assert_eq!(zone(30., 190.), None);
    }

    #[test]
    fn a_carousel_page_has_no_seams() {
        let mut zones = Zones::default();
        zones.cell(at(0, &[2]), true, false, Rect::new(0., 0., 300., 200.));
        let hit = zones.hit((2., 100.), None).unwrap();
        assert_eq!(hit.zone, Zone::Cell { slot: at(0, &[2]), filled: true });
        assert!(zones.hit((-3., 100.), None).is_none());
    }

    #[test]
    fn photo_edges_choose_side_by_side_or_above_and_below() {
        let mut zones = Zones::default();
        zones.photo(at(3, &[]), Rect::new(100., 100., 400., 300.));
        let part = |x, y| match zones.hit((x, y), None).map(|hit| hit.zone) {
            Some(Zone::Photo { part, .. }) => Some(part),
            _ => None,
        };
        assert_eq!(part(300., 250.), Some(Part::Center));
        assert_eq!(part(110., 250.), Some(Part::Left));
        assert_eq!(part(490., 250.), Some(Part::Right));
        assert_eq!(part(300., 105.), Some(Part::Top));
        assert_eq!(part(300., 395.), Some(Part::Bottom));
        // At a corner the relatively nearer edge wins.
        assert_eq!(part(102., 150.), Some(Part::Left));
        assert_eq!(part(150., 102.), Some(Part::Top));
        assert_eq!(part(50., 250.), None);
        let left = zones.hit((110., 250.), None).unwrap();
        assert_eq!(left.rect, Rect::new(100., 100., 200., 300.));
    }

    #[test]
    fn a_held_zone_keeps_its_band_until_the_pointer_clearly_leaves() {
        let mut zones = Zones::default();
        zones.photo(at(3, &[]), Rect::new(0., 0., 400., 300.));
        // The left band is 72px wide.
        let left = Zone::Photo { image: at(3, &[]), part: Part::Left };
        let center = Zone::Photo { image: at(3, &[]), part: Part::Center };
        let zone = |x, held: &Zone| zones.hit((x, 150.), Some(held)).unwrap().zone;
        assert_eq!(zone(75., &left), left);
        assert_eq!(zone(81., &left), center);
        assert_eq!(zone(70., &center), center);
        assert_eq!(zone(63., &center), left);

        let zones = grid();
        let seam = Zone::Gap { collection: at(1, &[]), index: 0 };
        let filled = Zone::Cell { slot: at(1, &[0]), filled: true };
        let zone = |x, held: &Zone| zones.hit((x, 75.), Some(held)).unwrap().zone;
        assert_eq!(zone(40., &seam), seam);
        assert_eq!(zone(34., &filled), filled);
    }

    #[test]
    fn narrow_cells_and_small_photos_keep_their_center_even_after_an_edge_hit() {
        let mut grid = Zones::default();
        grid.cell(at(1, &[0]), true, true, Rect::new(0., 0., 18., 40.));
        let center = Zone::Cell { slot: at(1, &[0]), filled: true };
        for x in [1., 17.] {
            let edge = grid.hit((x, 20.), None).unwrap().zone;
            assert!(matches!(edge, Zone::Gap { .. }));
            assert_eq!(grid.hit((9., 20.), Some(&edge)).unwrap().zone, center);
        }

        // At 160px across 32 columns the gap shrinks to 4px.
        grid.clear();
        grid.cell(at(1, &[0]), true, true, Rect::new(0., 0., 1.125, 40.));
        grid.cell(at(1, &[1]), true, true, Rect::new(5.125, 0., 1.125, 40.));
        assert_eq!(grid.hit((0.5625, 20.), None).unwrap().zone, center);

        let mut photos = Zones::default();
        photos.photo(at(0, &[]), Rect::new(0., 0., 24., 15.));
        let center = Zone::Photo { image: at(0, &[]), part: Part::Center };
        for point in [(1., 7.), (23., 7.), (12., 1.), (12., 14.)] {
            let edge = photos.hit(point, None).unwrap().zone;
            assert_ne!(edge, center);
            assert_eq!(photos.hit((12., 7.), Some(&edge)).unwrap().zone, center);
        }
    }

    #[test]
    fn a_drop_inside_wrapped_prose_snaps_to_the_paragraph_edge() {
        let viewport = Rect::new(0., 0., 600., 800.);
        let entries = vec![
            (at(0, &[]), Rect::new(0., 20., 600., 120.), false),
            (at(1, &[]), Rect::new(0., 150., 600., 40.), false),
        ];
        let line = |y| boundary(entries.clone(), viewport, viewport, (30., y));
        assert_eq!(line(50.), Some((at(0, &[]), false, Rect::new(0., 20., 600., 2.))));
        // The lower half lands at the next block's top edge.
        assert_eq!(line(110.), Some((at(1, &[]), false, Rect::new(0., 150., 600., 2.))));
        assert_eq!(line(185.).map(|(at, after, _)| (at, after)), Some((at(1, &[]), true)));
    }
}
