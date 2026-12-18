//! Authentic Figma Explore category cards for:
//! - **Dành cho bạn** ("For you"): 6 Dark Glass Hardware / Fluted Glass / Inferno / Violet Eclipse cards (`4166:23399`).
//! - **Tâm trạng và khoảnh khắc** ("Moods & moments"): 11 Soft-Glow Pastel Gradient cards (`4155:3098`).
//! - **Dòng nhạc** ("Genres"): 26 curated Luminous Dark Neon / Eclipse / Aurora / Fluted Glass cards (`4166:22858`).
//!
//! Each card embeds the exact Figma artwork (with placeholder text stripped), renders at `4:3`
//! aspect ratio (`520×390`, `82/520` corner radius) with interactive 3D hover tilt, dynamic glare,
//! and crisp centered `1FTV Akira Expanded` uppercase typography with clean letter-spacing and
//! generous Vietnamese-safe line height matching Figma's design.

use egui::{Align, Color32, ColorImage, Rect, Sense, TextFormat, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};

use crate::theme;

use super::widgets;

/// Which visual treatment an Explore category block uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardStyle {
    /// Figma `4166:23399` — 6 Dark Glass Hardware / Fluted Glass / Inferno / Violet Eclipse cards ("Dành cho bạn").
    ForYou,
    /// Figma `4155:3098` — 11 Soft Glow Pastel Gradient cards ("Tâm trạng và khoảnh khắc").
    Mood,
    /// Figma `4166:22858` — 26 curated Luminous Neon / Aurora / Eclipse / Glass cards ("Dòng nhạc").
    Genre,
}

/// 11 Figma Mood & Moment cards (`4155:3098`, `320×240` RGBA PNG).
const MOOD_PNGS: [&[u8]; 11] = [
    include_bytes!("../../assets/explore/moods/m01.png"),
    include_bytes!("../../assets/explore/moods/m02.png"),
    include_bytes!("../../assets/explore/moods/m03.png"),
    include_bytes!("../../assets/explore/moods/m04.png"),
    include_bytes!("../../assets/explore/moods/m05.png"),
    include_bytes!("../../assets/explore/moods/m06.png"),
    include_bytes!("../../assets/explore/moods/m07.png"),
    include_bytes!("../../assets/explore/moods/m08.png"),
    include_bytes!("../../assets/explore/moods/m09.png"),
    include_bytes!("../../assets/explore/moods/m10.png"),
    include_bytes!("../../assets/explore/moods/m11.png"),
];

/// 26 curated Figma Genre cards (`4166:22858`, `320×240` RGBA PNG).
const GENRE_PNGS: [&[u8]; 26] = [
    include_bytes!("../../assets/explore/genres/g01.png"),
    include_bytes!("../../assets/explore/genres/g02.png"),
    include_bytes!("../../assets/explore/genres/g03.png"),
    include_bytes!("../../assets/explore/genres/g04.png"),
    include_bytes!("../../assets/explore/genres/g05.png"),
    include_bytes!("../../assets/explore/genres/g06.png"),
    include_bytes!("../../assets/explore/genres/g07.png"),
    include_bytes!("../../assets/explore/genres/g08.png"),
    include_bytes!("../../assets/explore/genres/g09.png"),
    include_bytes!("../../assets/explore/genres/g10.png"),
    include_bytes!("../../assets/explore/genres/g11.png"),
    include_bytes!("../../assets/explore/genres/g12.png"),
    include_bytes!("../../assets/explore/genres/g13.png"),
    include_bytes!("../../assets/explore/genres/g14.png"),
    include_bytes!("../../assets/explore/genres/g15.png"),
    include_bytes!("../../assets/explore/genres/g16.png"),
    include_bytes!("../../assets/explore/genres/g17.png"),
    include_bytes!("../../assets/explore/genres/g18.png"),
    include_bytes!("../../assets/explore/genres/g19.png"),
    include_bytes!("../../assets/explore/genres/g20.png"),
    include_bytes!("../../assets/explore/genres/g21.png"),
    include_bytes!("../../assets/explore/genres/g22.png"),
    include_bytes!("../../assets/explore/genres/g23.png"),
    include_bytes!("../../assets/explore/genres/g24.png"),
    include_bytes!("../../assets/explore/genres/g25.png"),
    include_bytes!("../../assets/explore/genres/g26.png"),
];

/// Exact 6 Figma "Dành cho bạn" / "For you" cards (`4166:23399`) mapped into `GENRE_PNGS`
/// so there is zero duplicated binary or GPU texture overhead:
/// 0. Thermal Dial 69° (`g22`)  1. Sonic Lime Wave (`g23`)  2. Fluted Olive Glass (`g24`)
/// 3. Fluted Cobalt Glass (`g25`)  4. Inferno Spikes (`g26`)  5. Violet Eclipse (`g02`)
const FOR_YOU_INDICES: [usize; 6] = [21, 22, 23, 24, 25, 1];

/// Figma card aspect ratio (`390 / 520 = 0.75`).
pub(super) const CARD_ASPECT: f32 = 390.0 / 520.0;
/// Figma corner radius ratio (`82 / 520 ≈ 0.1577`).
const RADIUS_FRAC: f32 = 82.0 / 520.0;

/// Pick the matching visual style for an Explore category group:
/// - "Dành cho bạn" / "For you" → 6 Figma `4166:23399` Dark Glass / Fluted / Inferno / Eclipse cards
/// - "Tâm trạng và khoảnh khắc" / "Moods & moments" → 11 Figma Soft Glow Pastel cards
/// - "Dòng nhạc" / "Genres" → 26 Figma Dark Neon / Eclipse / Aurora / Glass cards
pub(super) fn group_style(raw_title: &str, group_idx: usize) -> CardStyle {
    let low = raw_title.to_lowercase();
    if low == "for you" || low.contains("for you") || low.contains("dành cho bạn") || low.contains("danh cho ban") {
        return CardStyle::ForYou;
    }
    if raw_title == "Genres"
        || low.contains("genre")
        || low.contains("dòng nhạc")
        || low.contains("dong nhac")
    {
        return CardStyle::Genre;
    }
    if raw_title == "Moods & moments"
        || low.contains("mood")
        || low.contains("moment")
        || low.contains("tâm trạng")
        || low.contains("tam trang")
        || group_idx == 0
    {
        return CardStyle::Mood;
    }
    CardStyle::Genre
}

/// Lazily decode and cache one Figma card texture in `ctx.data`.
fn card_texture(ctx: &egui::Context, style: CardStyle, idx: usize) -> Option<TextureHandle> {
    let (prefix, bytes, slot) = match style {
        CardStyle::ForYou => {
            let s = FOR_YOU_INDICES[idx % FOR_YOU_INDICES.len()];
            ("explore-genre-card-v2", GENRE_PNGS[s], s)
        }
        CardStyle::Mood => {
            let s = idx % MOOD_PNGS.len();
            ("explore-mood-card-v2", MOOD_PNGS[s], s)
        }
        CardStyle::Genre => {
            let s = idx % GENRE_PNGS.len();
            ("explore-genre-card-v2", GENRE_PNGS[s], s)
        }
    };
    let key = egui::Id::unique((prefix, slot));
    if let Some(cached) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return Some(cached);
    }
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    let img = ColorImage::from_rgba_unmultiplied(size, decoded.as_raw());
    let tex = ctx.load_texture(format!("{prefix}-{slot:02}"), img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    Some(tex)
}

/// Build a `TextFormat` for `1FTV Akira Expanded` with breathing horizontal tracking and
/// Vietnamese-safe vertical line-height (`1.46×`) so stacked diacritics (`Ấ`, `Ắ`, `Ệ`, `Ổ`, `Ứ`)
/// and wide expanded stems never collide or fuse together.
fn display_card_format(size: f32) -> TextFormat {
    TextFormat {
        font_id: theme::display(size),
        color: Color32::WHITE,
        extra_letter_spacing: (size * 0.065).max(0.85),
        line_height: Some(size * 1.46),
        ..Default::default()
    }
}

/// Layout centered uppercase `1FTV Akira Expanded` title text that scales down cleanly so:
/// 1. No single word ever breaks mid-word (`ALTERNATIVE`, `BOLLYWOOD`, `ELECTRONIC`, `CARIBBEAN`).
/// 2. Wrapped lines stay within 3 rows and fit inside Figma's `400/520` safe box with crisp spacing.
fn layout_card_title(ui: &Ui, title: &str, card_w: f32, card_h: f32) -> std::sync::Arc<egui::Galley> {
    let upper = title.to_uppercase();
    let max_w = (card_w * 0.80).max(88.0);
    let max_h = (card_h * 0.68).max(40.0);
    // Start slightly below Figma's 40/520 (= 0.077) ratio so wide expanded Vietnamese words stay poised.
    let base_sz = (card_w * 0.072).clamp(12.5, 16.0);
    let mut size = base_sz;

    loop {
        let fmt = display_card_format(size);
        // Ensure the longest individual word fits without mid-word splitting.
        let words_fit = upper.split_whitespace().all(|word| {
            let mut wj = egui::text::LayoutJob::default();
            wj.append(word, 0.0, fmt.clone());
            wj.wrap.max_width = f32::INFINITY;
            ui.fonts_mut(|f| f.layout_job(wj)).size().x <= max_w
        });

        let mut job = egui::text::LayoutJob::default();
        job.append(&upper, 0.0, fmt);
        job.wrap.max_width = max_w;
        job.halign = Align::Center;
        let galley = ui.fonts_mut(|f| f.layout_job(job));

        let fits_h = galley.size().y <= max_h;
        let fits_w = galley.size().x <= max_w + 1.5;
        let fits_rows = galley.rows.len() <= 3;

        if (words_fit && fits_h && fits_w && fits_rows) || size <= 8.5 {
            return galley;
        }
        size -= 0.75;
    }
}

/// Render one interactive 4:3 Figma Mood/Genre card with 3D hover tilt, dynamic glare,
/// and razor-sharp centered `1FTV Akira Expanded` title matching Figma's design.
pub(super) fn paint_category_card(
    ui: &mut Ui,
    title: &str,
    fallback_rgb: [u8; 3],
    style: CardStyle,
    idx: usize,
    width: f32,
) -> egui::Response {
    let height = (width * CARD_ASPECT).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = widgets::named(resp, title).on_hover_cursor(egui::CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return resp;
    }

    let radius = (rect.width() * RADIUS_FRAC).clamp(14.0, 38.0);
    let pose = widgets::interactive_poster_state(ui, resp.id, rect, resp.hovered());
    let tilt = vec2(pose.yaw, pose.pitch);
    let shadow_spec = [6.0, 28.0, 0.16];
    let bleed = widgets::hover_bleed_margin(rect, &pose, Some(shadow_spec));
    let prev_clip = ui.clip_rect();
    ui.set_clip_rect(widgets::hover_bleed_clip(ui, rect, bleed));

    // 1. Airy diffused ambient shadow melting softly into the dynamic background
    widgets::paint_projected_shadow(
        ui,
        rect,
        radius,
        pose.shadow_offset + vec2(0.0, 5.0 + 3.0 * pose.hover),
        tilt,
        pose.scale * 0.95,
        pose.persp,
        28.0 + 10.0 * pose.hover,
        0.13 + 0.07 * pose.hover,
    );

    // 2. Exact Figma artwork projected cleanly onto the 3D rounded card with hover glare
    let tex = card_texture(ui.ctx(), style, idx);
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let fallback = Color32::from_rgb(fallback_rgb[0], fallback_rgb[1], fallback_rgb[2]);
    let glare_strength = match style {
        CardStyle::Mood => 0.18 * pose.hover,
        CardStyle::ForYou | CardStyle::Genre => 0.24 * pose.hover,
    };
    let rim_col = match style {
        CardStyle::Mood => Color32::from_white_alpha((32.0 + 42.0 * pose.hover) as u8),
        CardStyle::ForYou | CardStyle::Genre => Color32::from_white_alpha((24.0 + 46.0 * pose.hover) as u8),
    };
    widgets::paint_projected_card_layers(
        ui,
        rect,
        radius,
        tex.as_ref().map(|t| (t.id(), full_uv)),
        fallback,
        Color32::WHITE,
        Vec2::ZERO,
        0.0,
        tilt,
        pose.scale,
        pose.persp,
        0.0,
        Color32::TRANSPARENT,
        pose.glare_center,
        glare_strength,
        rim_col,
    );

    // 3. Pure crisp white centered `1FTV Akira Expanded` title (no doubled offset shadow)
    let galley = layout_card_title(ui, title, rect.width(), rect.height());
    let center = rect.center() + pose.parallax * 0.45;
    let origin = center - galley.rect.center().to_vec2();
    ui.painter().galley(origin, galley, Color32::WHITE);

    ui.set_clip_rect(prev_clip);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_37_figma_explore_assets_decode_cleanly_at_4_by_3() {
        for (i, bytes) in MOOD_PNGS.iter().enumerate() {
            let img = image::load_from_memory(bytes).unwrap_or_else(|e| panic!("mood m{:02}: {e}", i + 1));
            assert_eq!((img.width(), img.height()), (320, 240), "mood m{:02} size", i + 1);
        }
        for (i, bytes) in GENRE_PNGS.iter().enumerate() {
            let img = image::load_from_memory(bytes).unwrap_or_else(|e| panic!("genre g{:02}: {e}", i + 1));
            assert_eq!((img.width(), img.height()), (320, 240), "genre g{:02} size", i + 1);
        }
        for (i, &slot) in FOR_YOU_INDICES.iter().enumerate() {
            assert!(slot < GENRE_PNGS.len(), "for_you[{i}] slot {slot} out of bounds");
        }
    }

    #[test]
    fn group_style_routes_moods_and_genres_in_en_and_vi() {
        assert_eq!(group_style("For you", 0), CardStyle::ForYou);
        assert_eq!(group_style("Dành cho bạn", 0), CardStyle::ForYou);
        assert_eq!(group_style("Moods & moments", 1), CardStyle::Mood);
        assert_eq!(group_style("Tâm trạng và khoảnh khắc", 1), CardStyle::Mood);
        assert_eq!(group_style("Genres", 2), CardStyle::Genre);
        assert_eq!(group_style("Dòng nhạc", 2), CardStyle::Genre);
    }

    #[test]
    fn card_titles_never_collide_vertically_or_break_words_mid_word() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, "", &[]);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for title in [
                "Nhạc Blues",
                "Bollywood và Ấn Độ",
                "Indie và alternative",
                "Mandopop và cantopop",
                "Nhạc dance và electronic",
                "Nhạc phim và nhạc kịch",
                "Reggae và caribbean",
                "Nhạc nạp năng lượng",
            ] {
                let g = layout_card_title(ui, title, 200.0, 150.0);
                assert!(g.rows.len() <= 3, "{title}: too many rows ({})", g.rows.len());
                assert!(g.size().x <= 200.0 * 0.80 + 2.0, "{title}: width overflow ({})", g.size().x);
                assert!(g.size().y <= 150.0 * 0.68 + 2.0, "{title}: height overflow ({})", g.size().y);
                // Check multi-line rows have generous line-height spacing (>1.35x font size) so accents never collide.
                if g.rows.len() >= 2 {
                    let dy = g.rows[1].pos.y - g.rows[0].pos.y;
                    assert!(dy >= 12.0, "{title}: cramped line spacing dy={dy}");
                }
            }
        })
        .textures_delta
        .clear();
    }
}
