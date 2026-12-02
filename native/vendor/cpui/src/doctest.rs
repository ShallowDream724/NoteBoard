//! Runs doc examples offscreen for two frames.

use crate::{App, Context, Offscreen, Theme, Ui};

struct Closure<F>(F);

impl<F: FnMut(&mut Ui<'_>) + 'static> App for Closure<F> {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        (self.0)(ui);
    }
}

/// Runs the interface declared by the closure `ui`.
pub fn show(ui: impl FnMut(&mut Ui<'_>) + 'static) {
    run(Closure(ui));
}

/// Runs the application `app`. Does nothing when no font can be found.
pub fn run(mut app: impl App) {
    let Ok(mut target) = Offscreen::new(400.0, 300.0, 1.0) else {
        return;
    };
    let mut ctx = Context::new(Theme::light());
    for _ in 0..2 {
        ctx.frame(&mut target, &mut app);
    }
}
