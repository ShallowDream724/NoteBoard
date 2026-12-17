//! A small, theme-specific landscape between the wordmark and open actions.
use std::sync::OnceLock;

use cpui::{Bitmap, Ui};

pub(super) fn show(ui: &mut Ui<'_>, width: f32, theme: usize) {
    static VIEWS: [OnceLock<Bitmap>; 3] = [const { OnceLock::new() }; 3];
    let scene = VIEWS[theme].get_or_init(|| landscape(theme));
    ui.image(scene).size(width, width * 0.19);
}

fn landscape(theme: usize) -> Bitmap {
    let (sun, far, middle, near, ink) = match theme {
        1 => ("#e3a45a", "#edd3b5", "#d0aa83", "#a9775f", "#956646"),
        2 => ("#c7d8ff", "#334366", "#435d82", "#6685aa", "#9eb6d8"),
        _ => ("#f8bd75", "#c6dcfa", "#94b8e8", "#528bc7", "#537da7"),
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="420" height="80" viewBox="0 0 420 80">
        <defs>
            <linearGradient id="fade">
                <stop stop-color="white" stop-opacity="0"/>
                <stop offset=".32" stop-color="white"/>
                <stop offset=".67" stop-color="white"/>
                <stop offset="1" stop-color="white" stop-opacity="0"/>
            </linearGradient>
            <mask id="mist"><rect width="420" height="80" fill="url(#fade)"/></mask>
        </defs>
        <g mask="url(#mist)">
            <circle cx="248" cy="33" r="14" fill="{sun}" opacity=".8"/>
            <path fill="{far}" opacity=".56" d="M0 70 Q49 65 88 49 T159 42 L190 52 Q202 56 221 50 L257 41 Q281 38 303 47 T364 57 L420 55 V80 H0Z"/>
            <path fill="{middle}" opacity=".51" d="M0 68 Q54 72 92 61 T152 48 Q179 50 215 60 T280 62 Q315 49 341 54 T420 69 V80 H0Z"/>
            <path fill="{near}" opacity=".32" d="M0 69 Q69 61 118 71 T212 70 Q239 62 270 61 T334 70 Q365 78 420 69 V80 H0Z"/>
            <path fill="none" stroke="{ink}" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.35" d="M162 27q4 0 6 3 2-4 7-5 M182 19q3 0 5 2 2-3 5-3 M188 33q3 0 4 2 1-2 4-3"/>
        </g>
    </svg>"##
    );
    let image = noteboard_render::rasterize_svg_at_scale(svg, 2.).expect("home panorama");
    Bitmap::from_rgba(image.width, image.height, image.rgba).expect("home panorama pixels")
}
