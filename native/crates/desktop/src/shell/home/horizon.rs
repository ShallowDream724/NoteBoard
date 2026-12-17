//! A small, theme-specific landscape between the wordmark and open actions.
use std::sync::OnceLock;

use cpui::{Bitmap, Ui};

pub(super) fn show(ui: &mut Ui<'_>, width: f32, theme: usize) {
    static VIEWS: [OnceLock<Bitmap>; 3] = [const { OnceLock::new() }; 3];
    let scene = VIEWS[theme].get_or_init(|| landscape(theme));
    ui.image(scene).size(width, width * 0.19);
}

fn daylight(sun: &str, ink: &str) -> String {
    format!(
        r#"<circle cx="248" cy="33" r="14" fill="{sun}" opacity=".8"/>
        <path fill="none" stroke="{ink}" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.35" d="M162 27q4 0 6 3 2-4 7-5 M182 19q3 0 5 2 2-3 5-3 M188 33q3 0 4 2 1-2 4-3"/>"#
    )
}

const NIGHT: &str = r##"
    <path fill="#d9e8ff" d="M249 11.5a14.5 14.5 0 1 0 14.5 19.6A14 14 0 0 1 249 11.5Z"/>
    <g fill="#b0cefa">
        <path d="M177 15q.6 4.4 4 5-3.4.6-4 5-.6-4.4-4-5 3.4-.6 4-5M286 18q.5 3.5 3.4 4-2.9.5-3.4 4-.5-3.5-3.4-4 2.9-.5 3.4-4"/>
        <circle cx="144" cy="30" r="1.25"/>
        <circle cx="207" cy="32" r="1.5"/>
        <circle cx="219" cy="14" r="1" opacity=".75"/>
        <circle cx="311" cy="35" r="1.3"/>
    </g>"##;

fn landscape(theme: usize) -> Bitmap {
    let (sky, far, middle, near) = match theme {
        1 => (
            daylight("#e3a45a", "#956646"),
            "#edd3b5",
            "#d0aa83",
            "#a9775f",
        ),
        2 => (NIGHT.to_owned(), "#334366", "#435d82", "#6685aa"),
        _ => (
            daylight("#f8bd75", "#537da7"),
            "#c6dcfa",
            "#94b8e8",
            "#528bc7",
        ),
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
            {sky}
            <path fill="{far}" opacity=".56" d="M0 70 Q49 65 88 49 T159 42 L190 52 Q202 56 221 50 L257 41 Q281 38 303 47 T364 57 L420 55 V80 H0Z"/>
            <path fill="{middle}" opacity=".51" d="M0 68 Q54 72 92 61 T152 48 Q179 50 215 60 T280 62 Q315 49 341 54 T420 69 V80 H0Z"/>
            <path fill="{near}" opacity=".32" d="M0 69 Q69 61 118 71 T212 70 Q239 62 270 61 T334 70 Q365 78 420 69 V80 H0Z"/>
        </g>
    </svg>"##
    );
    let image = noteboard_render::rasterize_svg_at_scale(svg, 2.).expect("home panorama");
    Bitmap::from_rgba(image.width, image.height, image.rgba).expect("home panorama pixels")
}
