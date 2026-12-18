//! Figma Shazam vector icon (`assets/shazam-icon.svg`) texture cache & painter.

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2};

use super::svg_icon;

const SHAZAM_SVG: &str = include_str!("../../assets/shazam-icon.svg");
const MASK_PX: usize = 96;
const VIEWBOX: f32 = 24.0;

#[derive(Clone)]
struct CachedTextures {
    badge: TextureHandle,
    mark: TextureHandle,
}

/// Paints the full Figma Shazam badge (circle with S cutout) centered at `center`,
/// tinted by `tint` (for the search bar button and command palette).
pub fn paint_badge(ui: &Ui, center: Pos2, size: f32, tint: Color32) {
    let tex = textures(ui.ctx()).badge;
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

/// Paints only the inner S-curves from the Figma Shazam SVG (for laying white over a
/// glowing blue Dynamic Island orb).
pub fn paint_s_mark(ui: &Ui, center: Pos2, size: f32, tint: Color32) {
    let tex = textures(ui.ctx()).mark;
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

fn textures(ctx: &egui::Context) -> CachedTextures {
    let key = egui::Id::unique("shazam-svg-textures");
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedTextures>(key)) {
        return cached;
    }
    let contours = svg_icon::parse_svg_contours(SHAZAM_SVG);
    let badge_img = svg_icon::rasterize_contours(&contours, VIEWBOX, MASK_PX);
    // Contours 1.. are the two symmetric S-curves inside the outer circle (contour 0).
    let mark_contours = if contours.len() > 1 { &contours[1..] } else { &contours[..] };
    let mark_img = svg_icon::rasterize_contours(mark_contours, VIEWBOX, MASK_PX);

    // Load textures outside any `ctx.data` / `ctx.data_mut` guard to avoid re-entrant locking.
    let badge = ctx.load_texture("shazam-badge-svg", badge_img, TextureOptions::LINEAR);
    let mark = ctx.load_texture("shazam-mark-svg", mark_img, TextureOptions::LINEAR);
    let cached = CachedTextures { badge, mark };
    ctx.data_mut(|d| d.insert_temp(key, cached.clone()));
    cached
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figma_shazam_svg_parses_three_contours_and_rasterizes_with_cutout() {
        let contours = svg_icon::parse_svg_contours(SHAZAM_SVG);
        assert_eq!(contours.len(), 3, "expected outer circle + 2 S hooks");
        let img = svg_icon::rasterize_contours(&contours, VIEWBOX, 48);
        assert_eq!(img.pixels[0].a(), 0);
        assert!(img.pixels[5 * 48 + 24].a() > 200, "top rim transparent");
        let mark = svg_icon::rasterize_contours(&contours[1..], VIEWBOX, 48);
        assert_eq!(mark.pixels[4 * 48 + 24].a(), 0);
        assert!(mark.pixels.iter().any(|p| p.a() > 200));
    }
}
