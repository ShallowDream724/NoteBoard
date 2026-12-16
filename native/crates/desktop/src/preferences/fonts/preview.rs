use std::{sync::mpsc, thread};

use cpui::{Bitmap, Color, Ui};
use cpui_render::{Font, FontSet, FontStack, Renderer};

use super::PREVIEW_HEIGHT as HEIGHT;
use crate::preferences::font_pack;

const WIDTH: f32 = 268.0;
const FONT_SIZE: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    chinese: bool,
    mono: bool,
    scale: f32,
    ink: Color,
    surface: Color,
}

impl Style {
    fn sample(self) -> &'static str {
        if self.chinese {
            "春风翻开新一页 Aa 123"
        } else if self.mono {
            "let total = count + 10;"
        } else {
            "A quiet morning, 123."
        }
    }
}

struct Candidate {
    family: String,
    style: Style,
}

impl Candidate {
    fn matches(&self, family: &str, style: Style) -> bool {
        self.family == family && self.style == style
    }
}

#[derive(Default)]
pub(super) struct Preview {
    pending: Option<(Candidate, mpsc::Receiver<Option<Bitmap>>)>,
    finished: Option<(Candidate, Option<Bitmap>)>,
}

impl Preview {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn show(&mut self, ui: &mut Ui<'_>, family: &str, chinese: bool, mono: bool) {
        let theme = ui.theme();
        let style = Style {
            chinese,
            mono,
            scale: ui.scale_factor(),
            ink: theme.foreground,
            surface: theme.surface,
        };
        if !ui.is_inert() {
            self.update(ui, family, style);
        }

        ui.row()
            .w_fill()
            .h(HEIGHT)
            .center()
            .children(|ui| match &self.finished {
                Some((candidate, bitmap)) if candidate.matches(family, style) => {
                    if let Some(bitmap) = bitmap {
                        ui.image(bitmap).size(WIDTH, HEIGHT).alt(style.sample());
                    } else {
                        ui.text("无法预览此字体").muted().text_sm();
                    }
                }
                _ if !ui.is_inert() => {
                    ui.text("正在生成预览…").muted().text_sm();
                }
                _ => {}
            });
    }

    fn update(&mut self, ui: &Ui<'_>, family: &str, style: Style) {
        if self
            .finished
            .as_ref()
            .is_some_and(|(candidate, _)| candidate.matches(family, style))
        {
            return;
        }
        self.finished = None;

        // Keep only one render in flight. If the pointer crosses several fonts before it
        // completes, the next render uses the candidate from the latest frame.
        if let Some((candidate, receiver)) = self.pending.take() {
            let bitmap = match receiver.try_recv() {
                Ok(bitmap) => bitmap,
                Err(mpsc::TryRecvError::Disconnected) => None,
                Err(mpsc::TryRecvError::Empty) => {
                    self.pending = Some((candidate, receiver));
                    return;
                }
            };
            if candidate.matches(family, style) {
                self.finished = Some((candidate, bitmap));
                return;
            }
        }

        let candidate = Candidate {
            family: family.to_owned(),
            style,
        };
        let family = candidate.family.clone();
        let (sender, receiver) = mpsc::channel();
        let wake = ui.waker();
        let worker = thread::Builder::new()
            .name("font-preview".into())
            .spawn(move || {
                if sender.send(render(&family, style)).is_ok() {
                    wake.wake();
                }
            });
        if worker.is_ok() {
            self.pending = Some((candidate, receiver));
        } else {
            self.finished = Some((candidate, None));
        }
    }
}

fn render(family: &str, style: Style) -> Option<Bitmap> {
    let specs = font_pack::specs(family);
    let stack = if style.mono {
        FontStack::monospaced(specs)
    } else {
        FontStack::proportional(specs)
    };
    let mut fonts = FontSet::default();
    fonts.cjk_language = Some("zh-CN".into());
    let font = Font::new(fonts.add(stack), FONT_SIZE);
    let mut renderer =
        Renderer::offscreen_with(WIDTH, HEIGHT, style.scale, style.surface, &fonts).ok()?;
    renderer.set_transparent(true);
    let sample = style.sample();
    renderer.draw(|frame| {
        let metrics = frame.metrics(font);
        let baseline = (HEIGHT + metrics.ascent - metrics.descent) / 2.0;
        let x = ((WIDTH - frame.measure(font, sample)) / 2.0).max(4.0);
        frame.text(font, (x, baseline), sample, style.ink, frame.bounds());
    });
    let snapshot = renderer.snapshot()?;
    let mut rgba = Vec::with_capacity(snapshot.pixels.len() * 4);
    for pixel in &snapshot.pixels {
        let [alpha, red, green, blue] = pixel.to_be_bytes();
        let straight = |channel: u8| {
            let alpha = u32::from(alpha).max(1);
            ((u32::from(channel) * 255 + alpha / 2) / alpha).min(255) as u8
        };
        rgba.extend_from_slice(&[straight(red), straight(green), straight(blue), alpha]);
    }
    Bitmap::from_rgba(snapshot.width, snapshot.height, rgba)
}
