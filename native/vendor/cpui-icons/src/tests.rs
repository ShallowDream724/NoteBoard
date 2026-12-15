use super::{GRID, IconName, Shape};

#[cfg(feature = "std")]
#[test]
fn every_icon_has_shapes_inside_the_grid() {
    for &icon in IconName::ALL {
        let shapes = icon.shapes();
        assert!(!shapes.is_empty(), "{icon:?} has no shapes");
        for shape in &shapes {
            let points = match *shape {
                Shape::Line { from, to } => [from, to, from, to, from],
                Shape::Circle { center, radius } => [
                    (center.0 - radius, center.1 - radius),
                    (center.0 + radius, center.1 + radius),
                    center,
                    center,
                    center,
                ],
                Shape::Arc {
                    center,
                    radius,
                    start,
                    end,
                } => {
                    // The ends, the middle and the quarter points of the arc as drawn.
                    let at = |t: f32| {
                        let angle = (start + (end - start) * t).to_radians();
                        (
                            center.0 + radius * angle.cos(),
                            center.1 + radius * angle.sin(),
                        )
                    };
                    [at(0.0), at(0.25), at(0.5), at(0.75), at(1.0)]
                }
            };
            for (x, y) in points {
                assert!(
                    (0.0..=GRID).contains(&x) && (0.0..=GRID).contains(&y),
                    "{icon:?} leaves the grid"
                );
            }
        }
    }
}

#[test]
fn arcs_run_clockwise() {
    for &icon in IconName::ALL {
        for shape in &icon.shapes() {
            if let Shape::Arc { start, end, .. } = *shape {
                assert!(end > start, "{icon:?} has an arc from {start} to {end}");
            }
        }
    }
}

#[test]
fn names_and_keywords_are_unique_and_present() {
    for (i, &icon) in IconName::ALL.iter().enumerate() {
        assert!(!icon.keywords().is_empty(), "{icon:?} has no keywords");
        assert!(
            IconName::ALL[..i].iter().all(|other| other.name() != icon.name()),
            "{icon:?} is listed twice"
        );
    }
}

#[cfg(feature = "std")]
#[test]
fn svg_has_one_element_per_shape() {
    for &icon in IconName::ALL {
        let svg = icon.to_svg();
        let elements = svg.matches("<line").count()
            + svg.matches("<circle").count()
            + svg.matches("<path").count();
        assert_eq!(elements, icon.shapes().len(), "{icon:?}");
        assert!(svg.ends_with("</svg>"));
    }
}

#[test]
fn placement_puts_an_edge_of_a_straight_line_on_a_whole_pixel() {
    for side in 12..=32 {
        let side = side as f32;
        // The width of the icon's size, and one that is not.
        for width in [super::STROKE_WIDTH * side / GRID, 1.25] {
            let place = IconName::Minus.placement(side, width);
            let y = place.offset.1 + 12.0 * place.side / GRID;
            let whole = |edge: f32| (edge - edge.round()).abs() < 1e-3;
            assert!(
                whole(y - width / 2.0) || whole(y + width / 2.0),
                "side {side}: the line is at {y}, {width} wide"
            );
        }
    }
}

#[test]
fn placement_changes_size_by_at_most_a_pixel_and_does_not_move_a_line_out_of_the_square() {
    for &icon in IconName::ALL {
        for side in (24..=80).map(|n| n as f32 / 2.0) {
            // The width of the icon's size, and strokes thick enough to reach its edge.
            for width in [super::STROKE_WIDTH * side / GRID, side / 4.0] {
                let place = icon.placement(side, width);
                assert!(
                    (place.side / side - 1.0).abs() <= 0.02 + 1e-4
                        && (place.side - side).abs() <= 1.0 + 1e-3,
                    "{icon:?} at {side}: {}",
                    place.side
                );
                let unit = place.side / GRID;
                for shape in &icon.shapes() {
                    let (low, high) = match *shape {
                        Shape::Line { from, to } => (
                            (from.0.min(to.0), from.1.min(to.1)),
                            (from.0.max(to.0), from.1.max(to.1)),
                        ),
                        Shape::Circle { center, radius } => (
                            (center.0 - radius, center.1 - radius),
                            (center.0 + radius, center.1 + radius),
                        ),
                        // An arc may be a part of a circle larger than the icon.
                        Shape::Arc { .. } => continue,
                    };
                    for (v, o, sign) in [
                        (low.0, place.offset.0, -1.0),
                        (low.1, place.offset.1, -1.0),
                        (high.0, place.offset.0, 1.0),
                        (high.1, place.offset.1, 1.0),
                    ] {
                        let inside = |edge: f32| (-1e-3..=side + 1e-3).contains(&edge);
                        // Where the edge is at the size taken, centered, and after the move.
                        let half = width * place.side / side / 2.0;
                        let kept = (side - place.side) / 2.0 + v * unit + sign * half;
                        let moved = o + v * unit + sign * half;
                        assert!(
                            !inside(kept) || inside(moved),
                            "{icon:?} at {side}, {width} wide, is moved out of its square: {moved}"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(feature = "std")]
#[test]
fn rounding_without_std_agrees_with_std() {
    use crate::place::Pixels;
    for n in -400..=400 {
        let v = n as f32 / 8.0;
        assert_eq!(v.floor_px(), v.floor(), "floor {v}");
        assert_eq!(v.ceil_px(), v.ceil(), "ceil {v}");
        assert_eq!(v.round_px(), v.round(), "round {v}");
    }
}
