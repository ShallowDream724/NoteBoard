//! What releasing or pasting at a zone does. A pure decision table: no
//! geometry, no document. Every source of media goes through it.

use super::zones::{Part, Zone};
use noteboard_document::{Arrange, OnFilled, PlaceTarget, SemanticAnchor};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Files, bitmaps or clipboard content: always fresh copies.
    New { count: usize },
    /// An image already in this note. `copy` while Ctrl is held.
    Existing { image: SemanticAnchor, copy: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Drop,
    /// Ctrl+V while the pointer rests on media, with no visible preview.
    HoverPaste,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub target: PlaceTarget,
    pub label: String,
    /// A hover paste can't show what it overwrites, so it asks first.
    pub confirm: bool,
}

/// `None` where the zone can't take this media; a hover paste then falls
/// back to the caret.
pub(crate) fn plan(origin: &Origin, zone: &Zone, via: Via, ask_before_replacing: bool) -> Option<Plan> {
    let paste = via == Via::HoverPaste;
    let (count, source) = match origin {
        Origin::New { count: 0 } => return None,
        Origin::New { count } => (*count, None),
        Origin::Existing { image, copy } => (1, Some((image, *copy))),
    };
    let moving = source.is_some_and(|(_, copy)| !copy);
    if source.is_some_and(|(image, _)| unchanged(image, zone, moving)) {
        return None;
    }
    let arrival = |new: &str| match source {
        None => new.to_owned(),
        Some((_, false)) => "移到这里".to_owned(),
        Some((_, true)) => "复制到这里".to_owned(),
    };
    // (target, label, whether a hover paste must ask first)
    let (target, label, asks) = match zone.clone() {
        Zone::Cell { slot, filled: false } => {
            (PlaceTarget::Cell { slot, filled: OnFilled::Replace }, arrival("松开填入"), false)
        }
        Zone::Cell { slot, filled: true } if moving => {
            (PlaceTarget::Cell { slot, filled: OnFilled::Swap }, "互换".to_owned(), false)
        }
        Zone::Cell { slot, filled: true } => {
            (PlaceTarget::Cell { slot, filled: OnFilled::Replace }, "替换".to_owned(), true)
        }
        Zone::Gap { .. } | Zone::Boundary { .. } if paste => return None,
        Zone::Gap { collection, index } => {
            (PlaceTarget::Gap { collection, index }, arrival("插到这里"), false)
        }
        Zone::Append { collection, last_page } => {
            let label = if last_page.is_some() { "新增一页" } else { "新增一行" };
            (PlaceTarget::Append { collection }, label.to_owned(), true)
        }
        Zone::Photo { image, part: Part::Center } if count == 1 => {
            let (filled, label, asks) = if moving {
                (OnFilled::Swap, "互换位置", false)
            } else {
                (OnFilled::Replace, "替换", true)
            };
            (PlaceTarget::Image { image, filled }, label.to_owned(), asks)
        }
        Zone::Photo { .. } if paste => return None,
        // Several images can't replace one: line them up beside it instead.
        Zone::Photo { image, part: Part::Center | Part::Right } => {
            (PlaceTarget::Beside { image, after: true }, "并排".to_owned(), false)
        }
        Zone::Photo { image, part: Part::Left } => {
            (PlaceTarget::Beside { image, after: false }, "并排".to_owned(), false)
        }
        Zone::Photo { image, part: part @ (Part::Top | Part::Bottom) } => {
            let after = part == Part::Bottom;
            let label = match (source, after) {
                (Some((_, false)), false) => "移到上方",
                (Some((_, false)), true) => "移到下方",
                (_, false) => "插在上方",
                (_, true) => "插在下方",
            };
            let arrange = arrangement(count);
            (PlaceTarget::Boundary { at: image, after, arrange }, label.to_owned(), false)
        }
        Zone::Boundary { at, after } => {
            let label = if count > 1 {
                format!("插入 {count} 张图片，排成宫格")
            } else {
                arrival("插入图片")
            };
            (PlaceTarget::Boundary { at, after, arrange: arrangement(count) }, label, false)
        }
    };
    Some(Plan { target, label, confirm: paste && asks && ask_before_replacing })
}

fn arrangement(count: usize) -> Arrange {
    if count > 1 { Arrange::Grid } else { Arrange::Separate }
}

/// Whether placing `image` at `zone` would leave everything where it is.
/// A copy next to its original is a real change; one onto itself is not.
fn unchanged(image: &SemanticAnchor, zone: &Zone, moving: bool) -> bool {
    // An image in a cell is addressed as `…, slot, 0`.
    let slot = image.path.split_last().map(|(_, slot)| SemanticAnchor {
        path: slot.to_vec(),
        ..image.clone()
    });
    match zone {
        Zone::Cell { slot: cell, .. } => slot.as_ref() == Some(cell),
        Zone::Gap { collection, index } => moving && slot.as_ref().is_some_and(|slot| {
            slot.path.split_last().is_some_and(|(&at, parent)| {
                same_block(slot, collection)
                    && parent == collection.path.as_slice()
                    && (*index == at || *index == at + 1)
            })
        }),
        Zone::Photo { image: target, part } => {
            target == image || moving && matches!(part, Part::Top | Part::Bottom)
                && adjacent(target, *part == Part::Bottom, image)
        }
        Zone::Boundary { at, after } => at == image || moving && adjacent(at, *after, image),
        Zone::Append { collection, last_page } => moving && last_page.is_some_and(|last| {
            same_block(image, collection)
                && image.path.strip_prefix(collection.path.as_slice()) == Some(&[last, 0][..])
        }),
    }
}

fn same_block(a: &SemanticAnchor, b: &SemanticAnchor) -> bool {
    a.block_index == b.block_index
}

fn adjacent(at: &SemanticAnchor, after: bool, image: &SemanticAnchor) -> bool {
    at.sibling(if after { 1 } else { -1 }).as_ref() == Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use OnFilled::{Replace, Swap};
    use Via::{Drop, HoverPaste};

    fn at(block_index: usize, path: &[usize]) -> SemanticAnchor {
        SemanticAnchor { block_index, path: path.to_vec(), byte_in_value: 0 }
    }

    fn new(count: usize) -> Origin {
        Origin::New { count }
    }

    fn moved(block: usize, path: &[usize]) -> Origin {
        Origin::Existing { image: at(block, path), copy: false }
    }

    fn copied(block: usize, path: &[usize]) -> Origin {
        Origin::Existing { image: at(block, path), copy: true }
    }

    fn cell(path: &[usize], filled: bool) -> Zone {
        Zone::Cell { slot: at(2, path), filled }
    }

    fn photo(block: usize, part: Part) -> Zone {
        Zone::Photo { image: at(block, &[]), part }
    }

    fn boundary(block: usize, after: bool) -> Zone {
        Zone::Boundary { at: at(block, &[]), after }
    }

    fn expect(target: PlaceTarget, label: &str, confirm: bool) -> Option<Plan> {
        Some(Plan { target, label: label.to_owned(), confirm })
    }

    #[test]
    fn decision_table() {
        let grid = at(2, &[]);
        let fill = |path: &[usize], filled| PlaceTarget::Cell { slot: at(2, path), filled };
        let beside = |after| PlaceTarget::Beside { image: at(5, &[]), after };
        let image = |filled| PlaceTarget::Image { image: at(5, &[]), filled };
        let between = |block, after, arrange| PlaceTarget::Boundary { at: at(block, &[]), after, arrange };
        #[rustfmt::skip]
        let cases: Vec<(&str, Origin, Zone, Via, Option<Plan>)> = vec![
            // Empty cell: fill it; an image from the note moves in.
            ("new into empty cell", new(1), cell(&[3], false), Drop, expect(fill(&[3], Replace), "松开填入", false)),
            ("several from an empty cell on", new(4), cell(&[3], false), Drop, expect(fill(&[3], Replace), "松开填入", false)),
            ("note image into empty cell", moved(2, &[0, 0]), cell(&[3], false), Drop, expect(fill(&[3], Replace), "移到这里", false)),
            ("copy into empty cell", copied(7, &[]), cell(&[3], false), Drop, expect(fill(&[3], Replace), "复制到这里", false)),
            ("hover paste into empty cell", new(1), cell(&[3], false), HoverPaste, expect(fill(&[3], Replace), "松开填入", false)),
            // Filled cell: new content replaces, a note image swaps.
            ("new over filled cell", new(1), cell(&[1], true), Drop, expect(fill(&[1], Replace), "替换", false)),
            ("hover paste over filled cell asks", new(1), cell(&[1], true), HoverPaste, expect(fill(&[1], Replace), "替换", true)),
            ("note image swaps with a cell", moved(2, &[0, 0]), cell(&[1], true), Drop, expect(fill(&[1], Swap), "互换", false)),
            ("standalone image swaps into a cell", moved(7, &[]), cell(&[1], true), Drop, expect(fill(&[1], Swap), "互换", false)),
            ("a copy replaces a cell", copied(2, &[0, 0]), cell(&[1], true), Drop, expect(fill(&[1], Replace), "替换", false)),
            // Seams and the end of a collection.
            ("new into a seam", new(2), Zone::Gap { collection: grid.clone(), index: 2 }, Drop,
                expect(PlaceTarget::Gap { collection: grid.clone(), index: 2 }, "插到这里", false)),
            ("note image into a seam", moved(2, &[0, 0]), Zone::Gap { collection: grid.clone(), index: 3 }, Drop,
                expect(PlaceTarget::Gap { collection: grid.clone(), index: 3 }, "移到这里", false)),
            ("no seams for hover paste", new(1), Zone::Gap { collection: grid.clone(), index: 2 }, HoverPaste, None),
            ("new row", new(1), Zone::Append { collection: grid.clone(), last_page: None }, Drop,
                expect(PlaceTarget::Append { collection: grid.clone() }, "新增一行", false)),
            ("hover paste asks before a new page", new(1), Zone::Append { collection: grid.clone(), last_page: Some(2) }, HoverPaste,
                expect(PlaceTarget::Append { collection: grid.clone() }, "新增一页", true)),
            // A standalone image: center replaces or swaps, sides pair up, top and bottom stack.
            ("new over an image", new(1), photo(5, Part::Center), Drop, expect(image(Replace), "替换", false)),
            ("hover paste over an image asks", new(1), photo(5, Part::Center), HoverPaste, expect(image(Replace), "替换", true)),
            ("note image swaps with an image", moved(2, &[0, 0]), photo(5, Part::Center), Drop, expect(image(Swap), "互换位置", false)),
            ("several over an image pair up", new(3), photo(5, Part::Center), Drop, expect(beside(true), "并排", false)),
            ("several can't be pasted onto one", new(3), photo(5, Part::Center), HoverPaste, None),
            ("left edge", new(1), photo(5, Part::Left), Drop, expect(beside(false), "并排", false)),
            ("right edge", moved(7, &[]), photo(5, Part::Right), Drop, expect(beside(true), "并排", false)),
            ("top edge", new(1), photo(5, Part::Top), Drop, expect(between(5, false, Arrange::Separate), "插在上方", false)),
            ("bottom edge moves", moved(2, &[0, 0]), photo(5, Part::Bottom), Drop, expect(between(5, true, Arrange::Separate), "移到下方", false)),
            ("edges don't take a hover paste", new(1), photo(5, Part::Left), HoverPaste, None),
            // Between blocks: one image stands alone, several form a grid.
            ("one image between blocks", new(1), boundary(3, true), Drop, expect(between(3, true, Arrange::Separate), "插入图片", false)),
            ("several between blocks", new(3), boundary(3, false), Drop, expect(between(3, false, Arrange::Grid), "插入 3 张图片，排成宫格", false)),
            ("cell image out between blocks", moved(2, &[0, 0]), boundary(4, false), Drop, expect(between(4, false, Arrange::Separate), "移到这里", false)),
            ("hover paste leaves text to the caret", new(1), boundary(3, true), HoverPaste, None),
            ("nothing to place", new(0), cell(&[3], false), Drop, None),
        ];
        for (name, origin, zone, via, expected) in cases {
            assert_eq!(plan(&origin, &zone, via, true), expected, "{name}");
        }
    }

    #[test]
    fn hover_paste_can_stop_asking() {
        let plan = plan(&new(1), &cell(&[1], true), HoverPaste, false).unwrap();
        assert!(!plan.confirm);
    }

    #[test]
    fn adjacent_photo_edges_and_last_carousel_page_allow_only_copies() {
        for (image, zone) in [
            (at(1, &[]), photo(2, Part::Top)),
            (at(2, &[]), photo(1, Part::Bottom)),
            (at(0, &[2, 1]), Zone::Photo { image: at(0, &[2, 2]), part: Part::Top }),
            (at(0, &[0, 0]), Zone::Append { collection: at(0, &[]), last_page: Some(0) }),
            (at(0, &[1, 2, 0]), Zone::Append { collection: at(0, &[1]), last_page: Some(2) }),
        ] {
            let origin = |copy| Origin::Existing { image: image.clone(), copy };
            assert_eq!(plan(&origin(false), &zone, Drop, true), None);
            assert!(plan(&origin(true), &zone, Drop, true).is_some());
        }
        let end = Zone::Append { collection: at(0, &[]), last_page: Some(1) };
        assert!(plan(&moved(0, &[0, 0]), &end, Drop, true).is_some());
        assert!(plan(&moved(1, &[1, 0]), &end, Drop, true).is_some());
    }

    #[test]
    fn dropping_an_image_where_it_already_is_does_nothing() {
        let grid = at(2, &[]);
        let unchanged: Vec<(Origin, Zone)> = vec![
            (moved(2, &[1, 0]), cell(&[1], true)),
            (copied(2, &[1, 0]), cell(&[1], true)),
            (moved(2, &[1, 0]), Zone::Gap { collection: grid.clone(), index: 1 }),
            (moved(2, &[1, 0]), Zone::Gap { collection: grid.clone(), index: 2 }),
            (moved(5, &[]), photo(5, Part::Left)),
            (moved(5, &[]), boundary(5, false)),
            (moved(5, &[]), boundary(4, true)),
            (moved(5, &[]), boundary(6, false)),
        ];
        for (origin, zone) in unchanged {
            assert_eq!(plan(&origin, &zone, Drop, true), None, "{origin:?} {zone:?}");
        }
        // A copy beside its original is new content.
        assert!(plan(&copied(5, &[]), &boundary(4, true), Drop, true).is_some());
        assert!(plan(&copied(2, &[1, 0]), &Zone::Gap { collection: grid.clone(), index: 2 }, Drop, true).is_some());
        // One step further is a real move.
        assert!(plan(&moved(2, &[1, 0]), &Zone::Gap { collection: grid, index: 3 }, Drop, true).is_some());
        assert!(plan(&moved(5, &[]), &boundary(6, true), Drop, true).is_some());
        assert!(plan(&moved(5, &[]), &boundary(4, false), Drop, true).is_some());
    }
}
