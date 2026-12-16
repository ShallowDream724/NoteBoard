use super::*;

pub(super) struct Drag {
    origin: (f32, f32),
    unit: Unit,
}

enum Unit {
    Character,
    Word(Selection),
    Paragraph,
}

impl Editor {
    pub(super) fn press_text(
        &mut self,
        region: &Region,
        nodes: &[Value],
        point: (f32, f32),
        presses: u32,
        shift: bool,
    ) {
        let (x, y) = point;
        let unit = if !shift
            && presses >= 3
            && let Some((start, end)) = region.paragraph()
        {
            self.set_caret(start);
            self.move_to(end, true);
            Unit::Paragraph
        } else if !shift
            && presses == 2
            && let Some(word) = region.word(nodes, x, y)
        {
            self.set_caret(word.0.clone());
            self.move_to(word.1.clone(), true);
            Unit::Word(word)
        } else {
            self.move_to(region.hit(x, y), shift);
            Unit::Character
        };
        self.dragging = Some(Drag {
            origin: point,
            unit,
        });
    }
}

impl Drag {
    pub(super) fn moved(&self, point: (f32, f32)) -> bool {
        !matches!(self.unit, Unit::Paragraph) && self.origin != point
    }

    pub(super) fn extend(
        &self,
        document: &Document,
        region: &Region,
        x: f32,
        y: f32,
        current: Option<&Selection>,
    ) -> Option<Selection> {
        let current = current?;
        let next = match &self.unit {
            Unit::Paragraph => return None,
            Unit::Character => {
                let head = region.hit(x, y);
                return (head != current.1).then(|| (current.0.clone(), head));
            }
            Unit::Word(original @ (start, end)) => {
                if self.origin == (x, y) && current == original {
                    return None;
                }
                let node = node_at_path(document, region.block, &region.path)?;
                let (left, right) = region.word(children(node), x, y).unwrap_or_else(|| {
                    let caret = region.hit(x, y);
                    (caret.clone(), caret)
                });
                // Pivot at the far edge of the original word, even after reversing direction.
                if compare(&left, start).is_lt() {
                    (end.clone(), left)
                } else {
                    (start.clone(), right)
                }
            }
        };
        (next != *current).then_some(next)
    }
}

impl Region {
    fn paragraph(&self) -> Option<Selection> {
        let lines = &self.layout.lines;
        Some((
            self.edge(lines.first()?, false)?,
            self.edge(lines.last()?, true)?,
        ))
    }

    fn word(&self, nodes: &[Value], x: f32, y: f32) -> Option<Selection> {
        let row = ((y - self.rect.y) / self.layout.line_height).max(0.) as usize;
        let line = &self.layout.lines[row.min(self.layout.lines.len() - 1)];
        let x = x - self.rect.x - line.origin;
        // Use the grapheme under the pointer, not the nearest insertion point.
        // Clamp clicks beyond a wrapped row to its final visible grapheme.
        let fragment = line
            .fragments
            .iter()
            .find(|f| line.stops[*f.stops.end()].x > x)
            .or_else(|| line.fragments.last())?;
        let stops = &line.stops[fragment.stops.clone()];
        let index = stops.partition_point(|stop| stop.x <= x).saturating_sub(1);
        let byte = stops[index.min(stops.len().checked_sub(2)?)].byte;
        let child = fragment.child;
        let text = nodes.get(child)?["text"].as_str()?;

        // A style boundary can fall inside a word. Hard breaks and inline objects
        // have no text and terminate the contiguous run.
        let mut first = child;
        let mut last = child;
        while first > 0 && nodes[first - 1]["text"].is_string() {
            first -= 1;
        }
        while last + 1 < nodes.len() && nodes[last + 1]["text"].is_string() {
            last += 1;
        }
        let anchor = |child, byte| {
            self.anchor(Stop {
                child: Some(child),
                byte,
                x: 0.,
            })
        };
        if first == last {
            let range = crate::words::at(text, byte);
            return Some((anchor(child, range.start), anchor(child, range.end)));
        }
        let mut joined = String::new();
        let mut pointed = byte;
        for (index, node) in nodes[first..=last].iter().enumerate() {
            if first + index == child {
                pointed += joined.len();
            }
            joined.push_str(node["text"].as_str()?);
        }
        let range = crate::words::at(&joined, pointed);
        let mut start = None;
        let mut offset = 0;
        for (index, node) in nodes[first..=last].iter().enumerate() {
            let end = offset + node["text"].as_str()?.len();
            if start.is_none() && range.start < end {
                start = Some(anchor(first + index, range.start - offset));
            }
            if range.end <= end {
                return Some((start?, anchor(first + index, range.end - offset)));
            }
            offset = end;
        }
        None
    }
}
