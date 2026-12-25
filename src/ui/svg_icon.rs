//! Shared SVG `<path d="...">` contour parser & 4x4 supersampled even-odd rasterizer
//! for crisp tinted Figma vector icons.

use std::sync::Arc;

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2};

#[cfg(test)]
const LIBRARY_SAVE_SVG: &str = include_str!("../../assets/library-save-icon.svg");
#[cfg(test)]
const SORT_TUNE_SVG: &str = include_str!("../../assets/sort-icon.svg");
const MASK_PX: usize = 96;
const VIEWBOX: f32 = 24.0;

/// Paints a cached Figma SVG icon with an explicit `viewbox` onto an arbitrary `Painter`.
pub fn paint_cached_vb_on(
    painter: &egui::Painter,
    ctx: &egui::Context,
    center: Pos2,
    size: f32,
    tint: Color32,
    cache_id: &str,
    svg: &str,
    viewbox: f32,
) {
    if size <= 0.5 || tint.a() == 0 {
        return;
    }
    let key = egui::Id::unique(("svg-cached-vb", cache_id));
    let tex = if let Some(cached) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        cached
    } else {
        let img = rasterize_svg_elements(&parse_svg_elements(svg), viewbox, MASK_PX);
        let tex = ctx.load_texture(cache_id, img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
        tex
    };
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

/// Paints a cached 24x24 Figma SVG icon onto an arbitrary `Painter` tinted by `tint` centered at `center`.
pub fn paint_cached_24_on(
    painter: &egui::Painter,
    ctx: &egui::Context,
    center: Pos2,
    size: f32,
    tint: Color32,
    cache_id: &str,
    svg: &str,
) {
    paint_cached_vb_on(painter, ctx, center, size, tint, cache_id, svg, VIEWBOX);
}

/// Paints a cached 32x32 Figma SVG icon tinted by `tint` centered at `center`.
pub fn paint_cached_32(ui: &Ui, center: Pos2, size: f32, tint: Color32, cache_id: &str, svg: &str) {
    paint_cached_vb_on(ui.painter(), ui.ctx(), center, size, tint, cache_id, svg, 32.0);
}

/// Paints a cached 24x24 Figma SVG icon tinted by `tint` centered at `center`.
pub fn paint_cached_24(ui: &Ui, center: Pos2, size: f32, tint: Color32, cache_id: &str, svg: &str) {
    paint_cached_24_on(ui.painter(), ui.ctx(), center, size, tint, cache_id, svg);
}

/// Authentic Solar icon set extracted directly from the user's Figma library (`4147:21702`).
/// Icons not present in the Figma set fall through untouched to the original icon renderer.
pub mod solar {
    use super::*;
    use crate::theme::icon;

    const HOUSE: &str = include_str!("../../assets/icons/solar/house.svg");
    const COMPASS: &str = include_str!("../../assets/icons/solar/compass.svg");
    const LIBRARY: &str = include_str!("../../assets/icons/solar/library.svg");
    const USERS: &str = include_str!("../../assets/icons/solar/users.svg");
    const SEARCH: &str = include_str!("../../assets/icons/solar/search.svg");
    const CHEVRON_LEFT: &str = include_str!("../../assets/icons/solar/chevron_left.svg");
    const CHEVRON_RIGHT: &str = include_str!("../../assets/icons/solar/chevron_right.svg");
    const CHEVRON_UP: &str = include_str!("../../assets/icons/solar/chevron_up.svg");
    const CHEVRON_DOWN: &str = include_str!("../../assets/icons/solar/chevron_down.svg");
    const PLAY: &str = include_str!("../../assets/icons/solar/play.svg");
    const PAUSE: &str = include_str!("../../assets/icons/solar/pause.svg");
    const SKIP_BACK: &str = include_str!("../../assets/icons/solar/skip_back.svg");
    const SKIP_FORWARD: &str = include_str!("../../assets/icons/solar/skip_forward.svg");
    const SHUFFLE: &str = include_str!("../../assets/icons/solar/shuffle.svg");
    const REPEAT: &str = include_str!("../../assets/icons/solar/repeat.svg");
    const REPEAT_1: &str = include_str!("../../assets/icons/solar/repeat_1.svg");
    const VOLUME_2: &str = include_str!("../../assets/icons/solar/volume_2.svg");
    const VOLUME_1: &str = include_str!("../../assets/icons/solar/volume_1.svg");
    const VOLUME_X: &str = include_str!("../../assets/icons/solar/volume_x.svg");
    const LIST_MUSIC: &str = include_str!("../../assets/icons/solar/list_music.svg");
    const LIST_PLUS: &str = include_str!("../../assets/icons/solar/list_plus.svg");
    const LIST_MINUS: &str = include_str!("../../assets/icons/solar/list_minus.svg");
    const LIST_CHECKS: &str = include_str!("../../assets/icons/solar/list_checks.svg");
    const DEVICES: &str = include_str!("../../assets/icons/solar/devices.svg");
    const CAST: &str = include_str!("../../assets/icons/solar/cast.svg");
    const HISTORY: &str = include_str!("../../assets/icons/solar/history.svg");
    const MENU_DOTS_V: &str = include_str!("../../assets/icons/solar/menu_dots_v.svg");
    const RADIO: &str = include_str!("../../assets/icons/solar/radio.svg");
    const VINYL: &str = include_str!("../../assets/icons/solar/vinyl.svg");
    const USER: &str = include_str!("../../assets/icons/solar/user.svg");
    const CIRCLE_USER: &str = include_str!("../../assets/icons/solar/circle_user.svg");
    const SETTINGS: &str = include_str!("../../assets/icons/solar/settings.svg");
    const LOGOUT: &str = include_str!("../../assets/icons/solar/logout.svg");
    const MUSIC: &str = include_str!("../../assets/icons/solar/music.svg");
    const SPARKLES: &str = include_str!("../../assets/icons/solar/sparkles.svg");
    const CHECK: &str = include_str!("../../assets/icons/solar/check.svg");
    const EXPAND: &str = include_str!("../../assets/icons/solar/expand.svg");
    const SHRINK: &str = include_str!("../../assets/icons/solar/shrink.svg");
    const VIDEO_FILL: &str = include_str!("../../assets/icons/solar/video_fill.svg");
    const UPLOAD: &str = include_str!("../../assets/icons/solar/upload.svg");
    const COPY: &str = include_str!("../../assets/icons/solar/copy.svg");
    const LINK: &str = include_str!("../../assets/icons/solar/link.svg");
    const CROWN: &str = include_str!("../../assets/icons/solar/crown.svg");
    const HEADPHONES: &str = include_str!("../../assets/icons/solar/headphones.svg");
    const DOWNLOAD: &str = include_str!("../../assets/icons/solar/download.svg");
    const FOLDER_OPEN: &str = include_str!("../../assets/icons/solar/folder_open.svg");
    const PIN: &str = include_str!("../../assets/icons/solar/pin.svg");
    const PIN_OFF: &str = include_str!("../../assets/icons/solar/pin_off.svg");
    const PIP: &str = include_str!("../../assets/icons/solar/pip.svg");
    const HEART_OUTLINE: &str = include_str!("../../assets/icons/solar/heart_outline.svg");
    const HEART_BOLD: &str = include_str!("../../assets/icons/solar/heart_bold.svg");
    const DISLIKE_OUTLINE: &str = include_str!("../../assets/icons/solar/dislike_outline.svg");
    const DISLIKE_BOLD: &str = include_str!("../../assets/icons/solar/dislike_bold.svg");
    const SAVE_LIBRARY: &str = include_str!("../../assets/icons/solar/save_library.svg");

    // Settings & tool icons
    const APPEARANCE: &str = include_str!("../../assets/icons/solar/appearance.svg");
    const WIDGET: &str = include_str!("../../assets/icons/solar/widget.svg");
    const EQUALIZER: &str = include_str!("../../assets/icons/solar/equalizer.svg");
    const AI_SOUND: &str = include_str!("../../assets/icons/solar/ai_sound.svg");
    const SLIDERS_H: &str = include_str!("../../assets/icons/solar/sliders_h.svg");
    const VIDEOS: &str = include_str!("../../assets/icons/solar/videos.svg");
    #[allow(dead_code)]
    const SHIELD: &str = include_str!("../../assets/icons/solar/shield.svg");
    #[allow(dead_code)]
    const ADVANCED: &str = include_str!("../../assets/icons/solar/advanced.svg");
    const ABOUT: &str = include_str!("../../assets/icons/solar/about.svg");
    const PENCIL: &str = include_str!("../../assets/icons/solar/pencil.svg");
    const CHILL_NIGHT: &str = include_str!("../../assets/icons/solar/chill_night.svg");
    const SPEED: &str = include_str!("../../assets/icons/solar/speed.svg");
    const SING_OFF: &str = include_str!("../../assets/icons/solar/sing_off.svg");
    const SING_ON: &str = include_str!("../../assets/icons/solar/sing_on.svg");

    pub fn paint_appearance(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-appearance", APPEARANCE);
    }
    pub fn paint_widget(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-widget", WIDGET);
    }
    pub fn paint_equalizer(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-equalizer", EQUALIZER);
    }
    /// AI Sound icon from Figma `4154:21923` (`32x32` viewBox: waveform bars + sparkle star).
    pub fn paint_ai_sound(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_32(ui, c, sz * 1.24, col, "solar-ai-sound", AI_SOUND);
    }
    /// Muziz Sing (Karaoke vocal separator) icons from Figma `4249:10333` (OFF) & `4249:10334` (ON).
    pub fn paint_sing(ui: &Ui, c: Pos2, sz: f32, active: bool, col: Color32) {
        if active {
            paint_cached_24(ui, c, sz * 1.14, col, "solar-sing-on", SING_ON);
        } else {
            paint_cached_24(ui, c, sz * 1.14, col, "solar-sing-off", SING_OFF);
        }
    }
    pub fn paint_sliders_h(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-sliders-h", SLIDERS_H);
    }
    pub fn paint_videos(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-videos", VIDEOS);
    }
    #[allow(dead_code)]
    pub fn paint_shield(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-shield", SHIELD);
    }
    #[allow(dead_code)]
    pub fn paint_advanced(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-advanced", ADVANCED);
    }
    pub fn paint_about(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.12, col, "solar-about", ABOUT);
    }
    pub fn paint_pencil(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.10, col, "solar-pencil", PENCIL);
    }
    /// Chill Night moon & stars icon from Figma `4229:7959` (`24x24` viewBox).
    pub fn paint_chill_night(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.08, col, "solar-chill-night", CHILL_NIGHT);
    }
    /// Playback speed gauge icon from Figma `4198:3172` (`24x24` viewBox).
    pub fn paint_speed(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24(ui, c, sz * 1.08, col, "solar-speed", SPEED);
    }
    pub fn paint_play_on(painter: &egui::Painter, ctx: &egui::Context, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24_on(painter, ctx, c, sz, col, "solar-play", PLAY);
    }
    pub fn paint_pause_on(painter: &egui::Painter, ctx: &egui::Context, c: Pos2, sz: f32, col: Color32) {
        paint_cached_24_on(painter, ctx, c, sz, col, "solar-pause", PAUSE);
    }
    pub fn paint_play(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_play_on(ui.painter(), ui.ctx(), c, sz, col);
    }
    pub fn paint_pause(ui: &Ui, c: Pos2, sz: f32, col: Color32) {
        paint_pause_on(ui.painter(), ui.ctx(), c, sz, col);
    }
    /// Solar Heart from Figma `4147:21790` (`Outline / Like / Heart` & `Bold / Like / Heart`)
    /// painted onto any `Painter` (inline widgets and unclipped `Order::Tooltip` Echo overlays).
    /// Keeps the `"icon-heart-"` texture name prefix expected by rating tests.
    pub fn paint_heart_on(painter: &egui::Painter, ctx: &egui::Context, c: Pos2, sz: f32, filled: bool, col: Color32) {
        let (id, svg) = if filled {
            ("icon-heart-solar-bold", HEART_BOLD)
        } else {
            ("icon-heart-solar-outline", HEART_OUTLINE)
        };
        paint_cached_24_on(painter, ctx, c, sz * 1.12, col, id, svg);
    }

    /// Solar Heart from Figma `4147:21790` (`Outline / Like / Heart` & `Bold / Like / Heart`).
    /// Keeps the `"icon-heart-"` texture name prefix expected by rating tests.
    pub fn paint_heart(ui: &Ui, c: Pos2, sz: f32, filled: bool, col: Color32) {
        paint_heart_on(ui.painter(), ui.ctx(), c, sz, filled, col);
    }
    /// Solar Dislike (`Outline / Like / Dislike` & `Bold / Like / Dislike`).
    pub fn paint_dislike(ui: &Ui, c: Pos2, sz: f32, filled: bool, col: Color32) {
        let (id, svg) = if filled {
            ("solar-dislike-bold", DISLIKE_BOLD)
        } else {
            ("solar-dislike-outline", DISLIKE_OUTLINE)
        };
        paint_cached_24(ui, c, sz * 1.12, col, id, svg);
    }

    /// Paint a standard UI icon glyph using its authentic Figma Solar SVG when available.
    /// Returns `false` for icons not present in the Figma set so they keep their original look.
    pub fn paint_glyph(ui: &Ui, glyph: char, center: Pos2, size: f32, color: Color32) -> bool {
        let (id, svg): (&str, &str) = match glyph {
            icon::HOUSE => ("solar-house", HOUSE),
            icon::COMPASS => ("solar-compass", COMPASS),
            icon::LIBRARY => ("solar-library", LIBRARY),
            icon::USERS => ("solar-users", USERS),
            icon::SEARCH => ("solar-search", SEARCH),
            icon::CHEVRON_LEFT => ("solar-chev-l", CHEVRON_LEFT),
            icon::CHEVRON_RIGHT => ("solar-chev-r", CHEVRON_RIGHT),
            icon::CHEVRON_UP => ("solar-chev-u", CHEVRON_UP),
            icon::CHEVRON_DOWN => ("solar-chev-d", CHEVRON_DOWN),
            icon::PLAY => ("solar-play", PLAY),
            icon::PAUSE => ("solar-pause", PAUSE),
            icon::SKIP_BACK => ("solar-skip-b", SKIP_BACK),
            icon::SKIP_FORWARD => ("solar-skip-f", SKIP_FORWARD),
            icon::SHUFFLE => ("solar-shuffle", SHUFFLE),
            icon::REPEAT => ("solar-repeat", REPEAT),
            icon::REPEAT_1 => ("solar-repeat-1", REPEAT_1),
            icon::VOLUME_2 => ("solar-vol-2", VOLUME_2),
            icon::VOLUME_1 => ("solar-vol-1", VOLUME_1),
            icon::VOLUME_X => ("solar-vol-x", VOLUME_X),
            icon::LIST_MUSIC => ("solar-list-music", LIST_MUSIC),
            icon::LIST_PLUS => ("solar-list-plus", LIST_PLUS),
            icon::LIST_MINUS => ("solar-list-minus", LIST_MINUS),
            icon::LIST_CHECKS => ("solar-list-checks", LIST_CHECKS),
            icon::MONITOR_SPEAKER => ("solar-devices", DEVICES),
            icon::CAST => ("solar-cast", CAST),
            icon::HISTORY => ("solar-history", HISTORY),
            icon::ELLIPSIS_VERTICAL => ("solar-dots-v", MENU_DOTS_V),
            icon::RADIO => ("solar-radio", RADIO),
            icon::DISC_3 => ("solar-vinyl", VINYL),
            icon::USER => ("solar-user", USER),
            icon::CIRCLE_USER => ("solar-circle-user", CIRCLE_USER),
            icon::SETTINGS => ("solar-settings", SETTINGS),
            icon::LOG_OUT => ("solar-logout", LOGOUT),
            icon::MUSIC => ("solar-music", MUSIC),
            icon::SPARKLES => ("solar-sparkles", SPARKLES),
            icon::CHECK => ("solar-check", CHECK),
            icon::EXPAND | icon::MAXIMIZE_2 => ("solar-expand", EXPAND),
            icon::SHRINK => ("solar-shrink", SHRINK),
            icon::VIDEO_FILL => ("solar-video-fill", VIDEO_FILL),
            icon::UPLOAD => ("solar-upload", UPLOAD),
            icon::COPY => ("solar-copy", COPY),
            icon::LINK => ("solar-link", LINK),
            icon::CROWN => ("solar-crown", CROWN),
            icon::HEADPHONES => ("solar-headphones", HEADPHONES),
            icon::DOWNLOAD => ("solar-download", DOWNLOAD),
            icon::FOLDER_OPEN => ("solar-folder-open", FOLDER_OPEN),
            icon::PIN => ("solar-pin", PIN),
            icon::PIN_OFF => ("solar-pin-off", PIN_OFF),
            icon::PICTURE_IN_PICTURE => ("solar-pip", PIP),
            icon::HEART => ("icon-heart-solar-outline", HEART_OUTLINE),
            icon::THUMBS_DOWN => ("solar-dislike-outline", DISLIKE_OUTLINE),
            icon::SAVE_LIBRARY => ("solar-save-library", SAVE_LIBRARY),
            icon::SORT_TUNE => ("solar-sliders-h", SLIDERS_H),
            _ => return false,
        };
        paint_cached_24(ui, center, size * 1.12, color, id, svg);
        true
    }

    #[cfg(test)]
    pub(super) const ALL_TEST_SVGS: &[(&str, &str)] = &[
        ("house", HOUSE), ("compass", COMPASS), ("library", LIBRARY), ("users", USERS),
        ("search", SEARCH), ("chevron_left", CHEVRON_LEFT), ("chevron_right", CHEVRON_RIGHT),
        ("chevron_up", CHEVRON_UP), ("chevron_down", CHEVRON_DOWN), ("play", PLAY), ("pause", PAUSE),
        ("skip_back", SKIP_BACK), ("skip_forward", SKIP_FORWARD), ("shuffle", SHUFFLE),
        ("repeat", REPEAT), ("repeat_1", REPEAT_1), ("volume_2", VOLUME_2), ("volume_1", VOLUME_1),
        ("volume_x", VOLUME_X), ("list_music", LIST_MUSIC), ("list_plus", LIST_PLUS),
        ("list_minus", LIST_MINUS), ("list_checks", LIST_CHECKS), ("devices", DEVICES),
        ("cast", CAST), ("history", HISTORY), ("menu_dots_v", MENU_DOTS_V), ("radio", RADIO),
        ("vinyl", VINYL), ("user", USER), ("circle_user", CIRCLE_USER), ("settings", SETTINGS),
        ("logout", LOGOUT), ("music", MUSIC), ("sparkles", SPARKLES), ("check", CHECK),
        ("expand", EXPAND), ("shrink", SHRINK), ("video_fill", VIDEO_FILL), ("upload", UPLOAD), ("copy", COPY),
        ("link", LINK), ("crown", CROWN), ("headphones", HEADPHONES), ("download", DOWNLOAD),
        ("folder_open", FOLDER_OPEN), ("pin", PIN), ("pin_off", PIN_OFF), ("pip", PIP), ("appearance", APPEARANCE),
        ("widget", WIDGET), ("equalizer", EQUALIZER), ("sliders_h", SLIDERS_H),
        ("videos", VIDEOS), ("shield", SHIELD), ("advanced", ADVANCED), ("about", ABOUT),
        ("pencil", PENCIL), ("heart_outline", HEART_OUTLINE), ("heart_bold", HEART_BOLD),
        ("dislike_outline", DISLIKE_OUTLINE), ("dislike_bold", DISLIKE_BOLD),
        ("save_library", SAVE_LIBRARY), ("sing_off", SING_OFF), ("sing_on", SING_ON),
    ];
}

/// Closed 2D contour extracted from an SVG shape element.
pub type Contour = Vec<[f32; 2]>;

/// One SVG vector element (`<path>`, `<circle>`, or `<ellipse>`) with its own fill rule.
pub struct SvgElement {
    contours: Vec<Contour>,
    even_odd: bool,
}

/// Extracts all closed polygon contours from every `<path>`, `<circle>`, and `<ellipse>` element.
pub fn parse_svg_contours(svg: &str) -> Vec<Contour> {
    parse_svg_elements(svg).into_iter().flat_map(|e| e.contours).collect()
}

fn ellipse_contour(cx: f32, cy: f32, rx: f32, ry: f32) -> Contour {
    const N: usize = 32;
    (0..N)
        .map(|i| {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

/// Extracts every fillable SVG element together with its fill rule (`evenodd` vs `nonzero`)
/// so multi-path icons composite cleanly without unintended self-cancellation.
pub fn parse_svg_elements(svg: &str) -> Vec<SvgElement> {
    let Ok(doc) = roxmltree::Document::parse(svg) else { return Vec::new() };
    let mut out = Vec::new();
    for node in doc.descendants() {
        if node.has_tag_name("path") {
            if let Some(d) = node.attribute("d") {
                let contours = parse_path_data(d);
                if !contours.is_empty() {
                    let even_odd = node.attribute("fill-rule").is_some_and(|r| r.eq_ignore_ascii_case("evenodd"));
                    out.push(SvgElement { contours, even_odd });
                }
            }
        } else if node.has_tag_name("circle") {
            let cx = node.attribute("cx").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let cy = node.attribute("cy").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let r = node.attribute("r").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            if r > 0.0 {
                out.push(SvgElement { contours: vec![ellipse_contour(cx, cy, r, r)], even_odd: false });
            }
        } else if node.has_tag_name("ellipse") {
            let cx = node.attribute("cx").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let cy = node.attribute("cy").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let rx = node.attribute("rx").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let ry = node.attribute("ry").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            if rx > 0.0 && ry > 0.0 {
                out.push(SvgElement { contours: vec![ellipse_contour(cx, cy, rx, ry)], even_odd: false });
            }
        }
    }
    out
}

fn parse_path_data(d: &str) -> Vec<Contour> {
    let tokens = tokenize_path(d);
    let mut contours = Vec::new();
    let mut cur = Vec::new();
    let mut pos = [0.0f32; 2];
    let mut start = [0.0f32; 2];
    let mut cmd = '\0';
    let mut i = 0;

    while i < tokens.len() {
        match tokens[i].as_str() {
            "M" | "m" | "L" | "l" | "H" | "h" | "V" | "v" | "C" | "c" => {
                cmd = tokens[i].chars().next().unwrap();
                i += 1;
                continue;
            }
            "Z" | "z" => {
                if cur.len() >= 3 {
                    contours.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                pos = start;
                cmd = '\0';
                i += 1;
                continue;
            }
            _ => {}
        }

        let num = |idx: usize| tokens.get(idx).and_then(|s| s.parse::<f32>().ok());
        match cmd {
            'M' | 'L' => {
                let (Some(x), Some(y)) = (num(i), num(i + 1)) else { break };
                if cmd == 'M' {
                    if cur.len() >= 3 {
                        contours.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                    start = [x, y];
                    cmd = 'L';
                }
                pos = [x, y];
                cur.push(pos);
                i += 2;
            }
            'm' | 'l' => {
                let (Some(dx), Some(dy)) = (num(i), num(i + 1)) else { break };
                let next = [pos[0] + dx, pos[1] + dy];
                if cmd == 'm' {
                    if cur.len() >= 3 {
                        contours.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                    start = next;
                    cmd = 'l';
                }
                pos = next;
                cur.push(pos);
                i += 2;
            }
            'H' => {
                let Some(x) = num(i) else { break };
                pos = [x, pos[1]];
                cur.push(pos);
                i += 1;
            }
            'h' => {
                let Some(dx) = num(i) else { break };
                pos = [pos[0] + dx, pos[1]];
                cur.push(pos);
                i += 1;
            }
            'V' => {
                let Some(y) = num(i) else { break };
                pos = [pos[0], y];
                cur.push(pos);
                i += 1;
            }
            'v' => {
                let Some(dy) = num(i) else { break };
                pos = [pos[0], pos[1] + dy];
                cur.push(pos);
                i += 1;
            }
            'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) =
                    (num(i), num(i + 1), num(i + 2), num(i + 3), num(i + 4), num(i + 5))
                else {
                    break;
                };
                flatten_cubic(pos, [x1, y1], [x2, y2], [x, y], 0, &mut cur);
                pos = [x, y];
                i += 6;
            }
            'c' => {
                let (Some(dx1), Some(dy1), Some(dx2), Some(dy2), Some(dx), Some(dy)) =
                    (num(i), num(i + 1), num(i + 2), num(i + 3), num(i + 4), num(i + 5))
                else {
                    break;
                };
                let p1 = [pos[0] + dx1, pos[1] + dy1];
                let p2 = [pos[0] + dx2, pos[1] + dy2];
                let p3 = [pos[0] + dx, pos[1] + dy];
                flatten_cubic(pos, p1, p2, p3, 0, &mut cur);
                pos = p3;
                i += 6;
            }
            _ => i += 1,
        }
    }
    if cur.len() >= 3 {
        contours.push(cur);
    }
    contours
}

fn tokenize_path(d: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() && !matches!(ch, 'e' | 'E') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(ch.to_string());
        } else if ch == ',' || ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if (ch == '-' || ch == '+') && !cur.is_empty() && !cur.ends_with(['e', 'E']) {
            out.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn flatten_cubic(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], depth: u8, out: &mut Vec<[f32; 2]>) {
    let dx = p3[0] - p0[0];
    let dy = p3[1] - p0[1];
    let d1 = ((p1[0] - p3[0]) * dy - (p1[1] - p3[1]) * dx).abs();
    let d2 = ((p2[0] - p3[0]) * dy - (p2[1] - p3[1]) * dx).abs();
    let len_sq = dx * dx + dy * dy;
    let flat = (d1 + d2) * (d1 + d2) <= 0.0025 * len_sq.max(1e-6);
    if flat || depth >= 8 {
        out.push(p3);
        return;
    }
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let p01 = mid(p0, p1);
    let p12 = mid(p1, p2);
    let p23 = mid(p2, p3);
    let p012 = mid(p01, p12);
    let p123 = mid(p12, p23);
    let p0123 = mid(p012, p123);
    flatten_cubic(p0, p01, p012, p0123, depth + 1, out);
    flatten_cubic(p0123, p123, p23, p3, depth + 1, out);
}

/// 4x4 supersampled rasterizer honoring per-element `fill-rule` (`evenodd` vs `nonzero`)
/// and compositing multiple elements by union so overlapping shapes never punch unwanted holes.
pub fn rasterize_svg_elements(elements: &[SvgElement], viewbox: f32, size: usize) -> Arc<ColorImage> {
    const SS: usize = 4;
    let mut pixels = vec![Color32::TRANSPARENT; size * size];
    let scale = viewbox / size as f32;
    let sub_step = 1.0 / SS as f32;

    for y in 0..size {
        for x in 0..size {
            let mut hits = 0u32;
            for sy in 0..SS {
                let py = (y as f32 + (sy as f32 + 0.5) * sub_step) * scale;
                for sx in 0..SS {
                    let px = (x as f32 + (sx as f32 + 0.5) * sub_step) * scale;
                    let inside = elements.iter().any(|el| {
                        if el.even_odd {
                            even_odd_contains(&el.contours, px, py)
                        } else {
                            non_zero_contains(&el.contours, px, py)
                        }
                    });
                    if inside {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let a = ((hits * 255 + (SS * SS) as u32 / 2) / (SS * SS) as u32) as u8;
                pixels[y * size + x] = Color32::from_rgba_unmultiplied(255, 255, 255, a);
            }
        }
    }

    Arc::new(ColorImage::new([size, size], pixels))
}

/// 4x4 supersampled even-odd rasterizer producing white RGBA with anti-aliased alpha.
pub fn rasterize_contours(contours: &[Contour], viewbox: f32, size: usize) -> Arc<ColorImage> {
    let el = [SvgElement { contours: contours.to_vec(), even_odd: true }];
    rasterize_svg_elements(&el, viewbox, size)
}

/// Fast 4x4 supersampled scanline rasterizer for arbitrary rectangular SVG viewBoxes,
/// returning coverage alpha in `[0.0, 1.0]` (row-major, `px_w * px_h`).
pub fn rasterize_svg_alpha_rect(elements: &[SvgElement], vb_w: f32, vb_h: f32, px_w: usize, px_h: usize) -> Vec<f32> {
    const SS: usize = 4;
    let mut alpha = vec![0.0f32; px_w * px_h];
    if px_w == 0 || px_h == 0 || vb_w <= 0.0 || vb_h <= 0.0 || elements.is_empty() {
        return alpha;
    }
    let scale_x = vb_w / px_w as f32;
    let scale_y = vb_h / px_h as f32;
    let inv_scale_x = px_w as f32 / vb_w;
    let sub_step = 1.0 / SS as f32;
    let inv_ss_sq = 1.0 / (SS * SS) as f32;

    // Sub-pixel horizontal coverage buffer for one scanline (px_w * SS sub-columns).
    let sub_w = px_w * SS;
    let mut row_cov = vec![0u8; sub_w];
    let mut hits: Vec<(f32, i32)> = Vec::with_capacity(64);

    for y in 0..px_h {
        let row_base = y * px_w;
        for sy in 0..SS {
            let py = (y as f32 + (sy as f32 + 0.5) * sub_step) * scale_y;
            row_cov.fill(0);

            for el in elements {
                hits.clear();
                for poly in &el.contours {
                    let n = poly.len();
                    if n < 3 {
                        continue;
                    }
                    let mut j = n - 1;
                    for i in 0..n {
                        let (xi, yi) = (poly[i][0], poly[i][1]);
                        let (xj, yj) = (poly[j][0], poly[j][1]);
                        if (yi <= py) != (yj <= py) {
                            let cross_x = xj + (py - yj) / (yi - yj) * (xi - xj);
                            let dir = if yi > yj { 1 } else { -1 };
                            hits.push((cross_x, dir));
                        }
                        j = i;
                    }
                }
                if hits.len() < 2 {
                    continue;
                }
                hits.sort_by(|a, b| a.0.total_cmp(&b.0));

                if el.even_odd {
                    for pair in hits.chunks_exact(2) {
                        let x0 = ((pair[0].0 * inv_scale_x) * SS as f32).ceil().max(0.0) as usize;
                        let x1 = ((pair[1].0 * inv_scale_x) * SS as f32).ceil().clamp(0.0, sub_w as f32) as usize;
                        for cell in &mut row_cov[x0.min(sub_w)..x1.min(sub_w)] {
                            *cell = 1;
                        }
                    }
                } else {
                    let mut winding = 0i32;
                    for k in 0..hits.len() - 1 {
                        winding += hits[k].1;
                        if winding != 0 {
                            let x0 = ((hits[k].0 * inv_scale_x) * SS as f32).ceil().max(0.0) as usize;
                            let x1 = ((hits[k + 1].0 * inv_scale_x) * SS as f32).ceil().clamp(0.0, sub_w as f32) as usize;
                            for cell in &mut row_cov[x0.min(sub_w)..x1.min(sub_w)] {
                                *cell = 1;
                            }
                        }
                    }
                }
            }

            let _ = scale_x;
            for x in 0..px_w {
                let s = x * SS;
                let sum = (row_cov[s] + row_cov[s + 1] + row_cov[s + 2] + row_cov[s + 3]) as f32;
                if sum > 0.0 {
                    alpha[row_base + x] += sum * inv_ss_sq;
                }
            }
        }
    }

    alpha
}

fn non_zero_contains(contours: &[Contour], x: f32, y: f32) -> bool {
    let mut winding = 0i32;
    for poly in contours {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = (poly[i][0], poly[i][1]);
            let (xj, yj) = (poly[j][0], poly[j][1]);
            if (yi <= y) != (yj <= y) {
                let cross_x = xj + (y - yj) / (yi - yj) * (xi - xj);
                if x < cross_x {
                    winding += if yi > yj { 1 } else { -1 };
                }
            }
            j = i;
        }
    }
    winding != 0
}

fn even_odd_contains(contours: &[Contour], x: f32, y: f32) -> bool {
    let mut inside = false;
    for poly in contours {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = (poly[i][0], poly[i][1]);
            let (xj, yj) = (poly[j][0], poly[j][1]);
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figma_library_save_and_sort_svgs_rasterize_cleanly() {
        let lib_c = parse_svg_contours(LIBRARY_SAVE_SVG);
        assert_eq!(lib_c.len(), 2, "folder_open has outer frame + inner opening cutout");
        let lib_img = rasterize_contours(&lib_c, VIEWBOX, 48);
        // Hollow interior around (13, 15) in 24x24 -> pixel (26, 30) should be transparent.
        assert_eq!(lib_img.pixels[30 * 48 + 26].a(), 0);
        // Folder top bar around (7, 5) -> pixel (14, 10) should be solid.
        assert!(lib_img.pixels[10 * 48 + 14].a() > 200);

        let sort_c = parse_svg_contours(SORT_TUNE_SVG);
        assert_eq!(sort_c.len(), 6, "tune has 6 horizontal/vertical bar segments");
        let sort_img = rasterize_contours(&sort_c, VIEWBOX, 48);
        // Middle bar around (16, 12) -> pixel (32, 24) should be solid.
        assert!(sort_img.pixels[24 * 48 + 32].a() > 200);
        // Background corner (0, 0) should be transparent.
        assert_eq!(sort_img.pixels[0].a(), 0);
    }

    #[test]
    fn all_figma_solar_icons_parse_and_rasterize_cleanly() {
        assert_eq!(solar::ALL_TEST_SVGS.len(), 65);
        for &(name, svg) in solar::ALL_TEST_SVGS {
            let els = parse_svg_elements(svg);
            assert!(!els.is_empty(), "Solar icon {name} produced no SVG elements");
            let img = rasterize_svg_elements(&els, VIEWBOX, 32);
            let solid = img.pixels.iter().filter(|p| p.a() > 160).count();
            assert!(solid >= 16, "Solar icon {name} had too few lit pixels ({solid})");
            assert_eq!(img.pixels[0].a(), 0, "Solar icon {name} should leave corner (0,0) transparent");
        }
    }

    #[test]
    fn muziz_about_watermark_svg_parses_and_rasterizes_cleanly() {
        const WM_SVG: &str = include_str!("../../assets/muziz-watermark.svg");
        let els = parse_svg_elements(WM_SVG);
        assert!(!els.is_empty(), "MY MUZIZ watermark SVG should parse at least 1 union path");
        let alpha = rasterize_svg_alpha_rect(&els, 1137.0, 374.92, 228, 75);
        let solid = alpha.iter().filter(|&&a| a > 0.5).count();
        assert!(solid > 2000, "MY MUZIZ watermark should fill generous vector area ({solid})");
    }
}
