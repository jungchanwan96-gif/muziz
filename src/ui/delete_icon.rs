//! Figma trash/delete vector icon (`assets/delete-icon.svg`).

use egui::{Color32, Pos2, Ui};

use super::svg_icon;

const DELETE_SVG: &str = include_str!("../../assets/delete-icon.svg");

/// Paints the Figma trash/delete icon centered at `center`, tinted by `tint`.
pub fn paint(ui: &Ui, center: Pos2, size: f32, tint: Color32) {
    svg_icon::paint_cached_24(ui, center, size, tint, "delete-icon-svg", DELETE_SVG);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figma_delete_svg_parses_contours_and_rasterizes_with_cutout_interior() {
        let contours = svg_icon::parse_svg_contours(DELETE_SVG);
        assert_eq!(contours.len(), 4, "outer silhouette + inner hollow + 2 vertical slats");
        let img = svg_icon::rasterize_contours(&contours, 24.0, 48);
        // Bottom rim (around y=20 -> row 40, x=12 -> col 24) should be opaque.
        assert!(img.pixels[40 * 48 + 24].a() > 200, "bottom rim of trash bin should be solid");
        // Left vertical slat inside bin (around x=10 -> col 20, y=12.5 -> row 25) should be solid.
        assert!(img.pixels[25 * 48 + 20].a() > 200, "left slat should be solid");
        // Space between slats (x=12 -> col 24, y=12.5 -> row 25) should be transparent.
        assert_eq!(img.pixels[25 * 48 + 24].a(), 0, "interior gap between slats must be transparent");
    }
}
