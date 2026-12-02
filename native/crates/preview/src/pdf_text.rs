use std::ops::Range;

/// Glyph coordinates relative to the visible page, with the origin at its top left.
#[derive(Clone, Copy, Debug)]
pub struct TextBounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl TextBounds {
    fn center(self) -> (f32, f32) {
        (
            (self.left + self.right) * 0.5,
            (self.top + self.bottom) * 0.5,
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Glyph {
    pub character: Option<char>,
    pub bounds: Option<TextBounds>,
}

#[derive(Default)]
pub struct PageText {
    pub(crate) glyphs: Vec<Glyph>,
}

impl PageText {
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.glyphs.len() * std::mem::size_of::<Glyph>()
    }

    pub fn position_at(&self, x: f32, y: f32, tolerance: (f32, f32)) -> Option<usize> {
        if tolerance.0 <= 0.0 || tolerance.1 <= 0.0 {
            return None;
        }
        let mut nearest: Option<(f32, usize)> = None;
        for (index, glyph) in self.glyphs.iter().enumerate() {
            let Some(bounds) = glyph.bounds else { continue };
            let dx = (bounds.left - x).max(x - bounds.right).max(0.0);
            let dy = (bounds.top - y).max(y - bounds.bottom).max(0.0);
            if dx > tolerance.0 || dy > tolerance.1 {
                continue;
            }
            let center_x = (bounds.left + bounds.right) / 2.0;
            let center_y = (bounds.top + bounds.bottom) / 2.0;
            let distance =
                ((x - center_x) / tolerance.0).powi(2) + ((y - center_y) / tolerance.1).powi(2);
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, index));
            }
        }
        let (_, index) = nearest?;
        let center = self.glyphs[index].bounds?.center();
        let normalize = |x: f32, y: f32| (x / tolerance.0, y / tolerance.1);
        let candidates = [index.checked_sub(1), index.checked_add(1)];
        // PDF reading order may be vertical or right-to-left even though the
        // glyph boxes use top-left device coordinates.
        let direction = candidates
            .into_iter()
            .flatten()
            .filter_map(|neighbor| {
                let other = self.glyphs.get(neighbor)?.bounds?.center();
                let (dx, dy) = normalize(other.0 - center.0, other.1 - center.1);
                let distance = dx * dx + dy * dy;
                let sign = if neighbor < index { -1.0 } else { 1.0 };
                (distance > 0.0001).then_some((distance, (dx * sign, dy * sign)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or((1.0, 0.0), |(_, direction)| direction);
        let pointer = normalize(x - center.0, y - center.1);
        let after = pointer.0 * direction.0 + pointer.1 * direction.1 >= 0.0;
        Some(index + usize::from(after))
    }

    pub fn rectangles(&self, range: Range<usize>) -> impl Iterator<Item = TextBounds> + '_ {
        self.selected(range).iter().filter_map(|glyph| glyph.bounds)
    }

    pub fn extract(&self, range: Range<usize>) -> String {
        self.selected(range)
            .iter()
            .filter_map(|glyph| glyph.character)
            .collect()
    }

    fn selected(&self, range: Range<usize>) -> &[Glyph] {
        self.glyphs
            .get(range.start.min(self.len())..range.end.min(self.len()))
            .unwrap_or_default()
    }
}
