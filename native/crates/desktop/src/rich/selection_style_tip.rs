//! A short, non-interactive shortcut cue. It uses the measured whitespace
//! after the line, never participates in paragraph layout or keyboard focus.
use super::{Document, Editor, Font, Palette, Rect, RichFormat, Ui};
use cpui::{Place, Style};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) enum Tip {
    #[default]
    Idle,
    Armed,
    Waiting(Instant),
    Showing(Instant),
    Done,
}

impl Tip {
    pub(super) fn arm(&mut self, enabled: bool) {
        if !matches!(self, Self::Done) {
            *self = if enabled { Self::Armed } else { Self::Idle };
        }
    }
}

// Use the same profile scope as the first-use Ctrl guide. Claim a slot only
// once there is room to draw, including when two windows are open at once.
#[cfg(not(test))]
fn claim() -> bool {
    let Ok(dir) = noteboard_workspace::state_directory() else {
        return false;
    };
    ["style-tip-seen", "style-tip-seen-twice"]
        .iter()
        .any(|name| std::fs::File::create_new(dir.join(name)).is_ok())
}

#[cfg(test)]
fn claim() -> bool {
    true
}

impl Editor {
    pub(in crate::rich) fn offer_style_tip(
        &mut self,
        doc: &Document,
        head: &noteboard_document::SemanticAnchor,
    ) {
        self.style_tip.arm(
            self.marks(doc, head)
                .iter()
                .any(RichFormat::is_text_style_mark),
        );
    }

    pub(super) fn show_style_tip(
        &mut self,
        ui: &mut Ui<'_>,
        doc: &Document,
        viewport: Rect,
        palette: Palette,
    ) {
        if matches!(self.style_tip, Tip::Idle | Tip::Done) {
            return;
        }
        let input = ui.input();
        let now = input.time.unwrap_or_else(Instant::now);
        let typing = !input.text.is_empty() || !input.preedit.is_empty();
        if !ui.window_focused()
            || input.pressed
            || input.scroll != 0.
            || !input.keys.is_empty()
            || !input.shortcuts.is_empty()
            || self.context_menu_open
            || self.annotation_body
            || self.caption_label.is_some()
            || typing && matches!(self.style_tip, Tip::Showing(_))
        {
            self.style_tip = Tip::Idle;
            return;
        }
        const PAUSE: Duration = Duration::from_millis(350);
        if typing || matches!(self.style_tip, Tip::Armed) {
            self.style_tip = Tip::Waiting(now + PAUSE);
            ui.request_repaint_after(PAUSE);
            return;
        }
        if let Tip::Waiting(when) = self.style_tip
            && now < when
        {
            ui.request_repaint_after(when - now);
            return;
        }
        let shortcut = self
            .bindings
            .first("markdown.clearStyles")
            .map(|key| key.to_string());
        let label = "退出格式";
        let text = Font::ui(12.);
        let key = Font::mono(12.);
        let label_width = ui.measure_text(text, label);
        let chord = shortcut
            .as_ref()
            .map_or(0., |s| ui.measure_text(key, s) + 12.);
        let width =
            8. + label_width + 8. + 23. + if shortcut.is_some() { 24. + chord } else { 0. } + 7.;
        let height = 26.;
        let Some((x, y)) = self.tip_position(doc, viewport, width, height) else {
            self.style_tip = Tip::Idle;
            return;
        };
        let since = match self.style_tip {
            Tip::Showing(start) => start,
            _ if claim() => {
                self.style_tip = Tip::Showing(now);
                now
            }
            _ => {
                self.style_tip = Tip::Done;
                return;
            }
        };
        let elapsed = now.saturating_duration_since(since).as_secs_f32();
        const END: f32 = 2.8;
        if elapsed >= END {
            self.style_tip = Tip::Idle;
            return;
        }
        let (alpha, glow) = if ui.theme().motion > 0. {
            let fade = (elapsed / 0.16).min((END - elapsed) / 0.24).clamp(0., 1.);
            ui.request_repaint_after(Duration::from_millis(24));
            (
                fade * fade * (3. - 2. * fade),
                (elapsed * std::f32::consts::PI / END).sin().powi(2),
            )
        } else {
            ui.request_repaint_after(Duration::from_secs_f32(END - elapsed));
            (1., 0.)
        };
        ui.decorative_overlay_with(Place::At(x, y), Style::row().size(width, height), |ui| {
            ui.canvas(width, height).decorative().paint(|p| {
                let ink = palette
                    .ink
                    .mix(palette.accent, 0.12 + 0.4 * glow)
                    .alpha(alpha);
                let border = palette
                    .border
                    .mix(palette.accent, 0.14 + 0.32 * glow)
                    .alpha(alpha);
                let paper = palette
                    .paper
                    .mix(palette.accent, 0.03 + 0.04 * glow)
                    .alpha(alpha);
                let baseline = |font| (height - p.font_line_height(font)) * 0.5;
                let (ty, ky) = (baseline(text), baseline(key));
                p.rounded(Rect::new(0., 0., width, height), 7., paper);
                p.text(text, (8., ty), label, palette.muted.alpha(alpha));
                let mut keycap = |left, w| {
                    p.rounded(Rect::new(left, 3., w, 20.), 4., border);
                    p.rounded(
                        Rect::new(left + 1., 4., w - 2., 17.),
                        3.,
                        palette.paper.alpha(alpha),
                    );
                };
                let left = 16. + label_width;
                keycap(left, 23.);
                if shortcut.is_some() {
                    keycap(left + 47., chord);
                }
                let mid = left + 11.5;
                p.line((mid - 5., 12.5), (mid + 5., 12.5), 1.4, ink);
                for dy in [-4., 4.] {
                    p.line((mid + 1., 12.5 + dy), (mid + 5., 12.5), 1.4, ink);
                }
                if let Some(shortcut) = &shortcut {
                    p.text(text, (left + 29., ty), "或", palette.muted.alpha(alpha));
                    p.text(key, (left + 53., ky - 0.5), shortcut, ink);
                }
            });
        });
    }

    fn tip_position(
        &self,
        doc: &Document,
        viewport: Rect,
        width: f32,
        height: f32,
    ) -> Option<(f32, f32)> {
        let (start, head) = self.selection()?;
        if start != head
            || self.keyboard_block != Some(head.block_index)
            || !self
                .marks(doc, head)
                .iter()
                .any(RichFormat::is_text_style_mark)
        {
            return None;
        }
        let (i, row, slot) = self.locate(head)?;
        let region = &self.regions[i];
        let line = &region.layout.lines[row];
        if line.width - line.stops[slot].x > 1. {
            return None;
        }
        let caret = self.caret_rect(head)?;
        let x = caret.x + 14.;
        if x + width + 6. > region.rect.right().min(viewport.right()) {
            return None;
        }
        // A completed preceding line may leave enough blank space to raise
        // the keys. Stay in the current line when the previous block is media.
        let above = caret.y - height + 3.;
        let previous = self.regions[..i].last();
        let room_above = above >= viewport.y + 4.
            && region.path.is_empty()
            && row == 0
            && (region.block == 0
                || previous.is_some_and(|prev| {
                    prev.block + 1 == region.block
                        && prev.path.is_empty()
                        && (prev.rect.bottom() <= above
                            || prev.layout.lines.last().is_some_and(|last| {
                                prev.rect.bottom() - prev.layout.line_height <= above
                                    && prev.rect.x + last.origin + last.width + 6. <= x
                            }))
                }));
        let y = if room_above {
            above
        } else {
            caret.y + (caret.h - height) * 0.5
        };
        (x >= viewport.x
            && y >= viewport.y
            && y + height <= viewport.bottom()
            && caret.y >= viewport.y
            && caret.bottom() <= viewport.bottom())
        .then_some((x, y))
    }
}
