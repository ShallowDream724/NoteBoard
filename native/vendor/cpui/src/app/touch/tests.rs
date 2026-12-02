use super::*;
use crate::theme::Theme;

fn setup() -> (Touch, Context, Instant) {
    (
        Touch::default(),
        Context::new(Theme::light()),
        Instant::now(),
    )
}

#[test]
fn a_tap_presses_and_releases_without_cancelling() {
    let (mut touch, mut ctx, now) = setup();
    touch.start(1, (10.0, 10.0), now, &mut ctx);
    assert!(ctx.input.pressed && ctx.input.down);
    touch.moved(1, (12.0, 13.0), &mut ctx.input);
    assert!(touch.end(1, (12.0, 13.0), false, &mut ctx.input));
    let input = &ctx.input;
    assert!(input.released && !input.down && !input.cancel);
    assert_eq!((input.scroll, input.scroll_x), (0.0, 0.0));
}

#[test]
fn moving_past_the_slop_scrolls_and_cancels_the_press() {
    let (mut touch, mut ctx, now) = setup();
    touch.start(1, (100.0, 100.0), now, &mut ctx);
    touch.moved(1, (100.0, 80.0), &mut ctx.input);
    touch.moved(1, (90.0, 60.0), &mut ctx.input);
    let input = &ctx.input;
    assert!(input.cancel && input.touch_scroll);
    // Moving up and left scrolls the content down and right, including the cancelling move.
    assert_eq!((input.scroll, input.scroll_x), (40.0, 10.0));
    assert_eq!(touch.poll(now + LONG_PRESS, &mut ctx.input), (false, None));
}

#[test]
fn holding_still_becomes_a_secondary_press() {
    let (mut touch, mut ctx, now) = setup();
    touch.start(1, (50.0, 50.0), now, &mut ctx);
    let (fired, wake) = touch.poll(now, &mut ctx.input);
    assert_eq!((fired, wake), (false, Some(now + LONG_PRESS)));
    let (fired, wake) = touch.poll(now + LONG_PRESS, &mut ctx.input);
    assert_eq!((fired, wake), (true, None));
    assert!(ctx.input.secondary && ctx.input.cancel);
    // Fires once; later movement does not scroll and the lift is not a click.
    ctx.input.end_frame();
    assert_eq!(
        touch.poll(now + 2 * LONG_PRESS, &mut ctx.input),
        (false, None)
    );
    touch.moved(1, (50.0, 90.0), &mut ctx.input);
    assert_eq!(ctx.input.scroll, 0.0);
    touch.end(1, (50.0, 90.0), false, &mut ctx.input);
    assert!(ctx.input.cancel && !ctx.input.secondary);
}

#[test]
fn other_fingers_are_ignored() {
    let (mut touch, mut ctx, now) = setup();
    touch.start(1, (10.0, 10.0), now, &mut ctx);
    ctx.input.end_frame();
    touch.start(2, (200.0, 200.0), now, &mut ctx);
    assert!(!ctx.input.pressed);
    touch.moved(2, (200.0, 300.0), &mut ctx.input);
    assert_eq!(ctx.input.pointer, Some((10.0, 10.0)));
    assert!(!touch.end(2, (200.0, 300.0), false, &mut ctx.input));
}
