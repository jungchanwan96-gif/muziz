//! Figma Spatial Audio on/off vector icons (`assets/spatial-off.svg` & `assets/spatial-on.svg`).

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2};

use super::svg_icon;

const SPATIAL_OFF_SVG: &str = include_str!("../../assets/spatial-off.svg");
const SPATIAL_ON_SVG: &str = include_str!("../../assets/spatial-on.svg");
const MASK_PX: usize = 96;
const VIEWBOX: f32 = 24.0;

#[derive(Clone)]
struct CachedTextures {
    off: TextureHandle,
    on: TextureHandle,
}

/// Paints the Figma `Spatial_On` (filled center orb) or `Spatial_Off` (hollow ring) icon
/// centered at `center`, tinted cleanly by `tint`.
pub fn paint(ui: &Ui, center: Pos2, size: f32, on: bool, tint: Color32) {
    let texs = textures(ui.ctx());
    let tex = if on { &texs.on } else { &texs.off };
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

fn textures(ctx: &egui::Context) -> CachedTextures {
    let key = egui::Id::unique("spatial-svg-textures");
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedTextures>(key)) {
        return cached;
    }
    let off_img = svg_icon::rasterize_contours(&svg_icon::parse_svg_contours(SPATIAL_OFF_SVG), VIEWBOX, MASK_PX);
    let on_img = svg_icon::rasterize_contours(&svg_icon::parse_svg_contours(SPATIAL_ON_SVG), VIEWBOX, MASK_PX);
    let off = ctx.load_texture("spatial-off-svg", off_img, TextureOptions::LINEAR);
    let on = ctx.load_texture("spatial-on-svg", on_img, TextureOptions::LINEAR);
    let cached = CachedTextures { off, on };
    ctx.data_mut(|d| d.insert_temp(key, cached.clone()));
    cached
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figma_spatial_svgs_rasterize_off_hollow_and_on_solid_center() {
        let off_c = svg_icon::parse_svg_contours(SPATIAL_OFF_SVG);
        let on_c = svg_icon::parse_svg_contours(SPATIAL_ON_SVG);
        assert_eq!(off_c.len(), 7, "Spatial_Off has 6 outer/ring contours + inner cutout");
        assert_eq!(on_c.len(), 6, "Spatial_On has 6 solid contours");

        let off_img = svg_icon::rasterize_contours(&off_c, VIEWBOX, 48);
        let on_img = svg_icon::rasterize_contours(&on_c, VIEWBOX, 48);
        // Center orb sits around (12.0, 10.95) in 24x24 viewbox -> pixel (24, 22) in 48x48.
        let center_idx = 22 * 48 + 24;
        assert_eq!(off_img.pixels[center_idx].a(), 0, "Spatial_Off center must be hollow");
        assert!(on_img.pixels[center_idx].a() > 200, "Spatial_On center must be solid filled");
    }
}
