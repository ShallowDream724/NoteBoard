use cpui::{App, Color, Context, Offscreen, Place, Rect, Theme, Ui};

// A narrow floating control repainting over a concealed answer must not leave
// a sharp seam when it moves away. Both the text and the control stay put.
struct Answer {
    overlay: bool,
}

impl App for Answer {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.canvas(120, 40).paint(|p| {
            p.rect(Rect::new(0., 0., 120., 40.), Color::hex(0xffffff));
            p.rect(Rect::new(26., 10., 2., 20.), Color::hex(0x0033cc));
            p.rect(Rect::new(30., 10., 5., 20.), Color::hex(0));
            if !p.response().hovered() {
                p.blur(Rect::new(30., 0., 24., 40.), 4.);
            }
        });
        if self.overlay {
            ui.overlay(Place::At(30., 14.)).w(5).children(|ui| {
                ui.canvas(5, 8).paint(|p| {
                    p.rect(Rect::new(0., 0., 5., 8.), Color::hex(0x3366ff));
                });
            });
        }
    }
}

#[test]
fn concealed_run_preserves_its_neighbour_and_recovers_after_a_partial_repaint() {
    let mut cx = Context::new(Theme::light());
    let mut target = Offscreen::new(128., 64., 1.).unwrap();
    let mut note = Answer { overlay: false };
    let mut paint = |overlay, pointer| {
        note.overlay = overlay;
        cx.input.pointer = pointer;
        cx.frame(&mut target, &mut note);
        let image = target.snapshot();
        [26, 29, 32, 38].map(|x| image.pixels[18 * image.width as usize + x] & 0xffffff)
    };
    let hidden = paint(false, None);
    assert_eq!(hidden[0], 0x0033cc);
    assert_ne!(hidden[1], 0xffffff);
    assert_ne!(hidden[2], 0);
    assert_ne!(paint(true, None), hidden);
    assert_eq!(paint(false, None), hidden);
    assert_eq!(paint(false, Some((32., 18.)))[2], 0);
    assert_eq!(paint(false, None), hidden);
}
