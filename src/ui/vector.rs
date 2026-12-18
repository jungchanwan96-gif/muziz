//! A theme's own icons: SVG path data, filled or stroked and drawn into a texture once per size.

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};

/// Paths as closed polygons in the path's own units.
#[cfg(test)]
fn flatten(d: &str) -> Vec<Vec<[f32; 2]>> {
    flatten_paths(d, false)
}

/// `close_ends`: a path that closes ends on its first point, for a stroke to go all the way round.
fn flatten_paths(d: &str, close_ends: bool) -> Vec<Vec<[f32; 2]>> {
    let mut tokens = Tokens { s: d.as_bytes(), i: 0 };
    let mut polys: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut start_x, mut start_y) = (0.0f32, 0.0f32);
    // The last control point, for S and T.
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let mut cmd = b'M';
    let mut last = b' ';
    while let Some(next) = tokens.command_or_number() {
        if let Some(c) = next {
            cmd = c;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'Z' => {
                // Z takes no numbers: one after it belongs to nothing, and would be read here for ever.
                if next.is_none() {
                    break;
                }
                if !cur.is_empty() {
                    if close_ends {
                        cur.push([start_x, start_y]);
                    }
                    polys.push(std::mem::take(&mut cur));
                }
                x = start_x;
                y = start_y;
            }
            b'M' => {
                let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else { break };
                if !cur.is_empty() {
                    polys.push(std::mem::take(&mut cur));
                }
                x = a + ox;
                y = b + oy;
                start_x = x;
                start_y = y;
                cur.push([x, y]);
                // More pairs after a move are lines.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else { break };
                x = a + ox;
                y = b + oy;
                cur.push([x, y]);
            }
            b'H' => {
                let Some(a) = tokens.number() else { break };
                x = a + ox;
                cur.push([x, y]);
            }
            b'V' => {
                let Some(a) = tokens.number() else { break };
                y = a + oy;
                cur.push([x, y]);
            }
            b'C' | b'S' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'S');
                let (x1, y1) = if smooth {
                    if matches!(last.to_ascii_uppercase(), b'C' | b'S') { (2.0 * x - cx, 2.0 * y - cy) } else { (x, y) }
                } else {
                    let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else { break };
                    (a + ox, b + oy)
                };
                let (Some(a), Some(b), Some(e), Some(f)) = (tokens.number(), tokens.number(), tokens.number(), tokens.number()) else { break };
                let (x2, y2, ex, ey) = (a + ox, b + oy, e + ox, f + oy);
                for k in 1..=12 {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    cur.push([u * u * u * x + 3.0 * u * u * t * x1 + 3.0 * u * t * t * x2 + t * t * t * ex, u * u * u * y + 3.0 * u * u * t * y1 + 3.0 * u * t * t * y2 + t * t * t * ey]);
                }
                cx = x2;
                cy = y2;
                x = ex;
                y = ey;
            }
            b'Q' | b'T' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'T');
                let (x1, y1) = if smooth {
                    if matches!(last.to_ascii_uppercase(), b'Q' | b'T') { (2.0 * x - cx, 2.0 * y - cy) } else { (x, y) }
                } else {
                    let (Some(a), Some(b)) = (tokens.number(), tokens.number()) else { break };
                    (a + ox, b + oy)
                };
                let (Some(e), Some(f)) = (tokens.number(), tokens.number()) else { break };
                let (ex, ey) = (e + ox, f + oy);
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    let u = 1.0 - t;
                    cur.push([u * u * x + 2.0 * u * t * x1 + t * t * ex, u * u * y + 2.0 * u * t * y1 + t * t * ey]);
                }
                cx = x1;
                cy = y1;
                x = ex;
                y = ey;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(e), Some(f)) = (tokens.number(), tokens.number(), tokens.number(), tokens.flag(), tokens.flag(), tokens.number(), tokens.number()) else { break };
                let (ex, ey) = (e + ox, f + oy);
                arc(&mut cur, [x, y], [ex, ey], rx, ry, rot, large, sweep);
                x = ex;
                y = ey;
            }
            _ => break,
        }
        last = cmd;
    }
    if !cur.is_empty() {
        polys.push(cur);
    }
    polys
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    /// `Some(Some(c))` a command, `Some(None)` a number comes next (the command repeats), `None` the end.
    fn command_or_number(&mut self) -> Option<Option<u8>> {
        self.skip();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() {
            self.i += 1;
            Some(Some(c))
        } else {
            Some(None)
        }
    }
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        Some(c == b'1')
    }
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let begin = self.i;
        let (mut dot, mut digits) = (false, false);
        while let Some(&c) = self.s.get(self.i) {
            let at_start = self.i == begin;
            match c {
                b'+' | b'-' if at_start => {}
                b'+' | b'-' if matches!(self.s[self.i - 1], b'e' | b'E') => {}
                b'0'..=b'9' => digits = true,
                b'.' if !dot => dot = true,
                b'e' | b'E' if digits => {}
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.s[begin..self.i]).ok()?.parse().ok()
    }
}

/// An elliptical arc as line segments (the SVG spec's endpoint-to-centre conversion).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<[f32; 2]>, from: [f32; 2], to: [f32; 2], rx: f32, ry: f32, rot: f32, large: bool, sweep: bool) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        out.push(to);
        return;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let k = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if k > 1.0 {
        rx *= k.sqrt();
        ry *= k.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let co = (num / den).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cxp, cyp) = (co * rx * y1 / ry, -co * ry * x1 / rx);
    let (cx, cy) = (cos * cxp - sin * cyp + (from[0] + to[0]) / 2.0, sin * cxp + cos * cyp + (from[1] + to[1]) / 2.0);
    let a0 = ((y1 - cyp) / ry).atan2((x1 - cxp) / rx);
    let a1 = ((-y1 - cyp) / ry).atan2((-x1 - cxp) / rx);
    let mut delta = a1 - a0;
    if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    } else if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    }
    let steps = ((delta.abs() / 0.2).ceil() as usize).clamp(2, 40);
    for i in 1..=steps {
        let a = a0 + delta * i as f32 / steps as f32;
        let (s, c) = a.sin_cos();
        out.push([cos * rx * c - sin * ry * s + cx, sin * rx * c + cos * ry * s + cy]);
    }
}

/// The outline of lines this wide with round ends and joins, as polygons all wound the same
/// way, so where they overlap the non-zero rule keeps them one shape.
fn stroke_outline(lines: &[Vec<[f32; 2]>], width: f32) -> Vec<Vec<[f32; 2]>> {
    const ROUND: usize = 16;
    let r = width / 2.0;
    let mut out = Vec::new();
    for line in lines {
        for (i, a) in line.iter().enumerate() {
            out.push((0..ROUND).map(|k| {
                let (s, c) = (-(k as f32) / ROUND as f32 * std::f32::consts::TAU).sin_cos();
                [a[0] + c * r, a[1] + s * r]
            }).collect());
            let Some(b) = line.get(i + 1) else { continue };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len > 0.0 {
                let (nx, ny) = (-dy / len * r, dx / len * r);
                out.push(vec![[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]]);
            }
        }
    }
    out
}

/// How much of each pixel the polygons cover, by the non-zero rule, on four lines a pixel.
fn coverage(polys: &[Vec<[f32; 2]>], w: usize, h: usize) -> Vec<f32> {
    const LINES: usize = 4;
    let mut cover = vec![0.0f32; w * h];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for row in 0..h * LINES {
        let y = (row as f32 + 0.5) / LINES as f32;
        crossings.clear();
        for poly in polys {
            for (i, a) in poly.iter().enumerate() {
                let b = &poly[(i + 1) % poly.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    crossings.push((a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 }));
                }
            }
        }
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
        let line = &mut cover[(row / LINES) * w..(row / LINES + 1) * w];
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(w as f32));
            if to <= from {
                continue;
            }
            for (x, c) in line.iter_mut().enumerate().take(to.ceil() as usize).skip(from.floor() as usize) {
                let span = (x as f32 + 1.0).min(to) - (x as f32).max(from);
                *c += span.max(0.0) / LINES as f32;
            }
        }
    }
    cover
}

/// `px` wide and tall, the path fitted inside and centred.
fn rasterize(icon: &crate::preset::VectorIcon, px: usize) -> ColorImage {
    let [vw, vh] = icon.view;
    let [ox, oy] = icon.origin;
    let scale = px as f32 / vw.max(vh).max(1.0);
    let (dx, dy) = ((px as f32 - vw * scale) / 2.0 - ox * scale, (px as f32 - vh * scale) / 2.0 - oy * scale);
    let mut polys = flatten_paths(&icon.d, icon.stroke > 0.0);
    for p in polys.iter_mut().flatten() {
        let x = p[0] * scale + dx;
        *p = [if icon.flip { px as f32 - x } else { x }, p[1] * scale + dy];
    }
    if icon.stroke > 0.0 {
        polys = stroke_outline(&polys, icon.stroke * scale);
    }
    let cover = coverage(&polys, px, px);
    let pixels = cover.iter().map(|c| Color32::from_white_alpha((c.clamp(0.0, 1.0) * 255.0) as u8)).collect();
    ColorImage { size: [px, px], source_size: Vec2::splat(px as f32), pixels }
}

/// Draws the theme's own icon by this name, if it has one.
pub fn paint(ui: &Ui, name: &str, center: Pos2, size: f32, color: Color32) -> bool {
    let Some(icon) = crate::preset::active().app.icons.get(name) else { return false };
    paint_icon(ui, name, icon, center, size, color);
    true
}

#[cfg(test)]
const DISLIKE_HAND: &str = "M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88Z";

#[cfg(test)]
fn heart_image(px: usize, filled: bool, line: f32) -> ColorImage {
    let s = px as f32 / 1.25 / 34.0;
    let mut pts: Vec<[f32; 2]> = (0..64)
        .map(|i| {
            let t = i as f32 / 64.0 * std::f32::consts::TAU;
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            [16.0 * t.sin().powi(3) * s + px as f32 / 2.0, (-y - 2.5) * s + px as f32 / 2.0]
        })
        .collect();
    let polys = if filled {
        vec![pts]
    } else {
        pts.push(pts[0]);
        stroke_outline(&[pts], line)
    };
    let pixels = coverage(&polys, px, px).iter().map(|c| Color32::from_white_alpha((c.clamp(0.0, 1.0) * 255.0) as u8)).collect();
    ColorImage { size: [px, px], source_size: Vec2::splat(px as f32), pixels }
}

#[cfg(test)]
const PENCIL: &str = "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497zm-6.174-1.812 4 4";

/// Solar Dislike (`Outline` when neutral, `Bold` when disliked), matching the Solar Heart beside it.
pub fn dislike(ui: &Ui, center: Pos2, size: f32, filled: bool, color: Color32) {
    super::svg_icon::solar::paint_dislike(ui, center, size, filled, color);
}

/// Figma `kara` (`4100:158515`): hollow microphone outline with cord (Lyrics OFF state).
const KARA_LINE: &str = "M18.294 4.41633C17.3724 3.45878 16.2445 2.89545 14.8982 2.85307C14.7357 2.84802 14.5731 2.84957 14.411 2.85813C12.0282 2.98603 10.0318 4.83271 9.79389 7.20579C9.77826 7.35857 9.77826 7.90441 9.74193 7.96351C9.49775 8.36083 8.98205 9.02641 8.71795 9.38914L6.082 12.9752L5.36861 13.9444C4.99746 14.4486 4.63842 14.846 4.68609 15.5069C4.71265 15.8766 4.80954 16.0885 4.99863 16.4007C3.90667 18.9942 6.23515 21.7634 9.04847 20.5606C9.40086 20.4078 9.74545 20.2383 10.0818 20.0536C10.6929 19.7243 11.3609 19.3021 12.0583 19.2193C12.5244 19.1637 13.1557 19.3095 13.5894 19.4809C13.7824 19.5575 13.9762 19.6364 14.1594 19.7336C14.5481 19.9319 14.9513 20.2892 15.4108 20.0987C15.6131 20.0124 15.7729 19.8499 15.855 19.6466C16.1644 18.8706 15.383 18.5218 14.8337 18.2322C14.736 18.1805 14.6341 18.1253 14.5333 18.0802C13.5343 17.6362 12.3685 17.3979 11.2969 17.6996C10.8011 17.8391 10.3576 18.0526 9.9068 18.2952C8.86211 18.857 7.12317 20.0373 6.48753 18.2994C6.40393 18.0705 6.36212 17.8283 6.36329 17.5849C7.32086 17.9359 7.76468 17.5654 8.48744 17.0142L9.29264 16.403L12.5943 13.8927L13.6621 13.079C13.8289 12.9523 14.0738 12.7536 14.2453 12.6416C15.7592 12.6957 16.852 12.4033 18.0092 11.3758C20.0333 9.57769 20.1689 6.36409 18.294 4.41633ZM10.7335 13.2438L7.78226 15.4902C7.52363 15.6916 7.25718 15.8906 6.9962 16.0893C6.77 15.8704 6.54731 15.648 6.32813 15.4221C6.76335 14.8001 7.25484 14.1543 7.70608 13.5405L10.2967 10.0193C10.3315 10.0508 10.5542 10.4396 10.6194 10.5298C11.0441 11.1169 11.6594 11.7055 12.3044 12.0433C11.8376 12.4305 11.2273 12.8679 10.7335 13.2438ZM14.8474 11.0181C13.0393 11.1052 11.5016 9.7196 11.4102 7.92074C11.3187 6.12188 12.7072 4.58856 14.5149 4.49331C16.3281 4.39767 17.8752 5.78521 17.967 7.58989C18.0588 9.39458 16.6609 10.9306 14.8474 11.0181Z";

/// Figma `kara` (`4100:158515`): solid filled microphone with cord (Lyrics ON state).
const KARA_FILL: &str = "M8.30946 9.68364C8.9136 11.6788 10.4626 13.2494 12.4266 13.8917L12.329 13.9659L9.04285 16.4766L8.24207 17.0879C7.52286 17.6392 7.08068 18.0093 6.12781 17.6583C6.12665 17.9016 6.16864 18.1441 6.25184 18.3731C6.88442 20.1106 8.61466 18.93 9.65418 18.3682C10.1026 18.1257 10.5439 17.913 11.037 17.7735C12.1032 17.4718 13.2637 17.7095 14.2577 18.1534C14.3579 18.1984 14.4594 18.2541 14.5565 18.3057C15.1031 18.5953 15.8809 18.9439 15.5731 19.7198C15.4915 19.9231 15.3321 20.0856 15.1307 20.1719C14.6737 20.3621 14.2724 20.0049 13.8856 19.8067C13.7036 19.7097 13.5109 19.6312 13.3192 19.5547C12.8877 19.3833 12.2586 19.2374 11.7948 19.293C11.101 19.3759 10.4359 19.7978 9.82801 20.127C9.49338 20.3116 9.15025 20.4811 8.79969 20.6338C6.00046 21.8363 3.68418 19.0679 4.77039 16.4747C4.58223 16.1625 4.48531 15.9498 4.45887 15.5801C4.41157 14.9194 4.76929 14.5218 5.13856 14.0176L5.84852 13.0489L8.30946 9.68364ZM14.4628 2.92485C15.3962 2.93302 16.2696 3.20207 17.0106 3.66509C17.3644 3.89252 17.6947 4.16955 18.0018 4.49028C18.0208 4.51004 18.0399 4.52972 18.0585 4.54985C18.0712 4.5634 18.0836 4.57733 18.0956 4.59087C18.1146 4.61145 18.133 4.63299 18.1513 4.65435C18.1726 4.67883 18.1941 4.70369 18.2147 4.72857L18.2196 4.73345C18.2273 4.74271 18.2347 4.75153 18.2421 4.76079C18.2592 4.7814 18.2761 4.8023 18.2929 4.82329C18.3045 4.83806 18.3158 4.85345 18.327 4.86821C18.4886 5.08153 18.6332 5.30895 18.7587 5.5479C18.7855 5.5992 18.8115 5.65169 18.8368 5.70415C18.9405 5.91981 19.029 6.14406 19.1005 6.37603C19.1273 6.46307 19.152 6.55169 19.1737 6.64068C19.1814 6.67044 19.1886 6.69977 19.1952 6.72954C19.1999 6.74937 19.2036 6.76987 19.2079 6.79009C19.2234 6.85995 19.2373 6.93098 19.2489 7.002C19.2536 7.02715 19.2577 7.05264 19.2616 7.07818C19.2643 7.09528 19.2675 7.11283 19.2694 7.12993C19.2733 7.15388 19.2761 7.17787 19.2792 7.2022C19.2827 7.22902 19.2858 7.25643 19.2889 7.28325C19.292 7.31309 19.295 7.34327 19.2977 7.3731C19.3008 7.40435 19.3032 7.43559 19.3055 7.46685C19.3063 7.47266 19.3071 7.47921 19.3075 7.4854C19.3094 7.51062 19.3102 7.53596 19.3114 7.56157C19.3118 7.56576 19.3124 7.57008 19.3124 7.57427C19.3124 7.57621 19.3134 7.57916 19.3134 7.5811C19.3138 7.59139 19.314 7.60207 19.3143 7.61235C19.3151 7.63127 19.3155 7.65009 19.3163 7.669C19.3171 7.69854 19.3179 7.7287 19.3182 7.75786C19.319 7.80364 19.319 7.84978 19.3182 7.89556C19.3105 8.41522 19.2222 8.93338 19.0536 9.42778C19.0415 9.46238 19.0293 9.49807 19.0165 9.53228C19.0076 9.55705 18.9978 9.58172 18.9882 9.6065C18.9769 9.63602 18.9651 9.66584 18.953 9.69536C18.9527 9.69672 18.9527 9.69819 18.952 9.69927C18.9388 9.73152 18.925 9.76369 18.911 9.79595C18.8589 9.91452 18.8019 10.0313 18.7401 10.1456C18.725 10.1742 18.7091 10.2023 18.6932 10.2305C18.6773 10.2589 18.6611 10.2875 18.6444 10.3155C18.6281 10.3434 18.6107 10.371 18.5936 10.3985C18.5765 10.4265 18.5588 10.4543 18.5409 10.4815C18.5234 10.509 18.5058 10.5364 18.4872 10.5635C18.4324 10.6448 18.3746 10.7252 18.3143 10.8038C18.3125 10.8067 18.3097 10.8096 18.3075 10.8126C18.2496 10.888 18.1898 10.9623 18.1268 11.0342C18.1237 11.0381 18.1206 11.0421 18.1171 11.0459C18.0988 11.0673 18.0795 11.0885 18.0604 11.1094C18.0574 11.1132 18.0531 11.1173 18.0497 11.1211C18.0435 11.1281 18.0377 11.1357 18.0311 11.1426C18.0133 11.162 17.9953 11.1812 17.9774 11.2002C17.9712 11.2069 17.9645 11.2141 17.9579 11.2208C17.8814 11.2992 17.8014 11.3754 17.7186 11.4493C17.5096 11.6358 17.3025 11.7982 17.0946 11.9385C16.6114 12.2553 16.0754 12.4835 15.5087 12.6114C15.0441 12.7066 14.5466 12.7345 13.993 12.7159C13.2887 12.6564 12.6259 12.448 12.037 12.1211C12.0385 12.1197 12.0404 12.1187 12.0419 12.1172C11.4296 11.795 10.8436 11.2444 10.4237 10.6846C10.3825 10.6275 10.3434 10.5683 10.3046 10.5088C10.3007 10.5027 10.2957 10.4968 10.2919 10.4903C10.2464 10.416 10.1905 10.3219 10.1434 10.2442L10.1425 10.2432C9.77858 9.59981 9.55516 8.86406 9.51551 8.0772C9.51318 8.0326 9.51179 7.988 9.51063 7.94341C9.5289 7.76574 9.53139 7.39986 9.54383 7.27935C9.5586 7.13127 9.5803 6.98467 9.60828 6.84087C9.61137 6.8258 9.6136 6.81063 9.61707 6.79595C9.62252 6.7699 9.62882 6.74387 9.63465 6.71782C9.81973 5.91707 10.2062 5.17237 10.7714 4.54497C10.9956 4.29584 11.2418 4.07271 11.5057 3.87798C11.5243 3.86446 11.5425 3.85009 11.5614 3.83696C11.5804 3.82305 11.5997 3.81045 11.619 3.79693C11.6395 3.7826 11.66 3.7679 11.6805 3.75396C11.7097 3.73413 11.7395 3.71441 11.7694 3.69536C11.7834 3.68643 11.7984 3.67793 11.8124 3.669C12.1012 3.48868 12.4093 3.33793 12.7323 3.21978L12.7333 3.2188C12.7865 3.19977 12.8404 3.18061 12.8944 3.16314C12.9492 3.14525 13.0048 3.12927 13.0604 3.11333C13.0887 3.1052 13.1177 3.09627 13.1464 3.08892C13.1548 3.08661 13.1633 3.08439 13.1718 3.08208C13.1931 3.07664 13.2154 3.0719 13.2372 3.06646C13.2585 3.06103 13.2799 3.05587 13.3016 3.05083C13.3109 3.04889 13.3197 3.04593 13.329 3.044C13.3612 3.03661 13.394 3.03009 13.4266 3.02349C13.43 3.02273 13.433 3.02227 13.4364 3.02153C13.4736 3.01417 13.5111 3.00664 13.5487 3.00005C13.5499 2.99966 13.5518 2.99907 13.5526 2.99907C13.5901 2.99251 13.628 2.98632 13.6659 2.98052C13.6678 2.97974 13.6704 2.97954 13.6727 2.97954C13.7116 2.97372 13.7513 2.96799 13.7909 2.96294C13.8171 2.95948 13.8434 2.95685 13.87 2.95415C13.8856 2.95221 13.9013 2.95082 13.9169 2.94927C13.9902 2.9419 14.0635 2.93558 14.1376 2.93169C14.2379 2.92625 14.339 2.92388 14.4393 2.92388C14.447 2.92388 14.4551 2.92448 14.4628 2.92485Z";

/// Draw the Figma lyrics microphone icon: outlined (`Line`) when off, solid filled (`Fill`) when on.
pub fn lyrics(ui: &Ui, center: Pos2, size: f32, filled: bool, color: Color32) {
    use std::sync::OnceLock;

    static LINE: OnceLock<crate::preset::VectorIcon> = OnceLock::new();
    static FILL: OnceLock<crate::preset::VectorIcon> = OnceLock::new();
    let make = |d: &str| crate::preset::VectorIcon { view: [24.0, 24.0], origin: [0.0, 0.0], d: d.to_owned(), flip: false, stroke: 0.0 };
    if filled {
        let icon = FILL.get_or_init(|| make(KARA_FILL));
        paint_icon(ui, "kara-fill", icon, center, size, color);
    } else {
        let icon = LINE.get_or_init(|| make(KARA_LINE));
        paint_icon(ui, "kara-line", icon, center, size, color);
    }
}

/// The pencil over a playlist's own cover, for editing it (Figma Solar Bold Pen 2).
pub fn pencil(ui: &Ui, center: Pos2, size: f32, color: Color32) {
    super::svg_icon::solar::paint_pencil(ui, center, size, color);
}

/// Lucide's wifi-off (ISC): over a page that can't load while offline.
pub const WIFI_OFF: &str = "M12 20h.01M8.5 16.429a5 5 0 0 1 7 0M5 12.859a10 10 0 0 1 5.17-2.69M19 12.859a10 10 0 0 0-2.007-1.523M2 8.82a15 15 0 0 1 4.177-2.643M22 8.82a15 15 0 0 0-11.288-3.764M2 2l20 20";

/// A Lucide icon (ISC) the icon font hasn't got, by its path data, stroked as the font's are.
pub fn lucide(ui: &Ui, d: &'static str, center: Pos2, size: f32, color: Color32) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static ICONS: OnceLock<Mutex<HashMap<&'static str, &'static crate::preset::VectorIcon>>> = OnceLock::new();
    let icon = *ICONS.get_or_init(Mutex::default).lock().unwrap().entry(d).or_insert_with(|| {
        Box::leak(Box::new(crate::preset::VectorIcon { view: [24.0, 24.0], origin: [0.0, 0.0], d: d.to_owned(), flip: false, stroke: 2.0 }))
    });
    paint_icon(ui, "lucide", icon, center, size, color);
}

fn paint_icon(ui: &Ui, name: &str, icon: &crate::preset::VectorIcon, center: Pos2, size: f32, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    // Sizes in steps of two pixels, so a growing icon doesn't make a texture every frame.
    let px = (((size * ppp) as usize + 1) & !1).clamp(8, 256);
    let key = egui::Id::unique(("vector-icon", icon.d.as_ptr() as usize, icon.d.len(), px));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<TextureHandle>(key)).unwrap_or_else(|| {
        let tex = ui.ctx().load_texture(format!("icon-{name}-{px}"), rasterize(icon, px), TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
        tex
    });
    let rect = Rect::from_center_size(center, vec2(size, size));
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(tex.id(), rect, uv, color);
}

/// The name a theme gives the icon drawn for this glyph.
pub fn name_of(glyph: char) -> Option<&'static str> {
    use crate::theme::icon;
    Some(match glyph {
        icon::HOUSE => "home",
        icon::COMPASS => "explore",
        icon::LIBRARY => "library",
        icon::SKIP_BACK => "previous",
        icon::SKIP_FORWARD => "next",
        icon::LIST_MUSIC => "up_next",
        icon::MIC_VOCAL => "lyrics",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pencil reads as its body and the line across it, all inside Lucide's 24×24.
    #[test]
    fn the_pencil_is_its_body_and_a_line() {
        let polys = flatten(PENCIL);
        assert_eq!(polys.len(), 2, "{polys:?}");
        assert!(polys.iter().flatten().all(|p| (0.0..=24.0).contains(&p[0]) && (0.0..=24.0).contains(&p[1])));
        // The line across it, from (15, 5) to (19, 9).
        let line = &polys[1];
        assert!((line[0][0] - 15.0).abs() < 0.01 && (line[0][1] - 5.0).abs() < 0.01, "{line:?}");
        assert!((line[line.len() - 1][0] - 19.0).abs() < 0.01 && (line[line.len() - 1][1] - 9.0).abs() < 0.01, "{line:?}");
    }

    fn icon(d: &str) -> crate::preset::VectorIcon {
        crate::preset::VectorIcon { view: [10.0, 10.0], origin: [0.0, 0.0], d: d.into(), flip: false, stroke: 0.0 }
    }

    #[test]
    fn compact_numbers_and_implicit_lines_parse() {
        let polys = flatten("M1-1.5.5 2zm1 1h1v1z");
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0], vec![[1.0, -1.5], [0.5, 2.0]]);
        assert_eq!(polys[0].len(), 2);
    }

    #[test]
    fn kara_line_is_hollow_and_fill_is_solid() {
        let make = |d: &str| crate::preset::VectorIcon { view: [24.0, 24.0], origin: [0.0, 0.0], d: d.to_owned(), flip: false, stroke: 0.0 };
        let px = 48usize;
        let line_img = rasterize(&make(KARA_LINE), px);
        let fill_img = rasterize(&make(KARA_FILL), px);
        // Center of the microphone capsule in 24x24 space is (~14.7, ~7.7) -> pixel (29, 15).
        let idx = 15 * px + 29;
        assert_eq!(line_img.pixels[idx].a(), 0, "KARA_LINE head interior must stay hollow");
        assert_eq!(fill_img.pixels[idx].a(), 255, "KARA_FILL head interior must be solidly filled");
    }

    #[test]
    fn the_thumbs_down_fills_its_box_like_the_heart_beside_it() {
        let points: Vec<[f32; 2]> = flatten(DISLIKE_HAND).into_iter().flatten().collect();
        let (min_x, max_x) = points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (min_y, max_y) = points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        // Lucide's 24-unit box with its 2-unit margin, the shape centred in it.
        assert!((2.0..2.5).contains(&min_x) && (21.9..22.1).contains(&max_x), "x {min_x}..{max_x}");
        assert!((1.9..2.1).contains(&min_y) && (21.9..22.1).contains(&max_y), "y {min_y}..{max_y}");
        let cover: f32 = rasterize(&crate::preset::VectorIcon { view: [24.0, 24.0], origin: [0.0, 0.0], d: DISLIKE_HAND.into(), flip: false, stroke: 0.0 }, 24).pixels.iter().map(|p| f32::from(p.a()) / 255.0).sum();
        // A hand, not a sliver or the whole box.
        assert!((150.0..300.0).contains(&cover), "covers {cover} of 576 px");
    }

    /// The heart's outline fits in its texture with room to spare, and its line is solid
    /// somewhere: a soft edge all the way round never reaches full cover (#505).
    #[test]
    fn the_heart_outline_is_whole_and_solid() {
        for px in [18, 24, 48] {
            let img = heart_image(px, false, 1.7);
            let a = |x: usize, y: usize| img.pixels[y * px + x].a();
            assert!((0..px).all(|i| a(i, 0) == 0 && a(i, px - 1) == 0 && a(0, i) == 0 && a(px - 1, i) == 0), "touches the edge at {px} px");
            assert!(img.pixels.iter().any(|p| p.a() == 255), "no solid pixel at {px} px");
            // The middle is empty, the inside drawn separately fills it.
            assert_eq!(a(px / 2, px / 2), 0);
            assert_eq!(heart_image(px, true, 1.7).pixels[px / 2 * px + px / 2].a(), 255);
        }
    }

    #[test]
    fn a_filled_square_covers_what_it_should() {
        let img = rasterize(&icon("M0 0H5V10H0Z"), 10);
        assert_eq!(img.pixels[0].a(), 255);
        assert_eq!(img.pixels[4].a(), 255);
        assert_eq!(img.pixels[5].a(), 0);
    }

    #[test]
    fn an_opposite_winding_hole_stays_filled_only_when_it_should() {
        // Same direction: non-zero fills the inside. Opposite: a hole.
        let same = rasterize(&icon("M0 0H10V10H0ZM3 3H7V7H3Z"), 10);
        let hole = rasterize(&icon("M0 0H10V10H0ZM3 3V7H7V3Z"), 10);
        assert_eq!(same.pixels[55].a(), 255);
        assert_eq!(hole.pixels[55].a(), 0);
    }

    #[test]
    fn a_stroke_draws_the_line_and_keeps_its_overlaps() {
        let img = rasterize(&crate::preset::VectorIcon { stroke: 2.0, ..icon("M2 5H8M5 2V8") }, 10);
        // On each line, and where they cross (the windings add, they don't cancel).
        assert_eq!(img.pixels[5 * 10 + 3].a(), 255);
        assert_eq!(img.pixels[3 * 10 + 5].a(), 255);
        assert_eq!(img.pixels[5 * 10 + 5].a(), 255);
        // Round ends reach past the end, and the corners stay empty.
        assert!(img.pixels[5 * 10 + 1].a() > 100);
        assert_eq!(img.pixels[0].a(), 0);
    }

    #[test]
    fn a_stroke_goes_all_the_way_round_a_closed_path() {
        let img = rasterize(&crate::preset::VectorIcon { stroke: 1.0, ..icon("M2 2H8V8H2Z") }, 10);
        // The closing side, and the inside stays empty.
        assert!(img.pixels[5 * 10 + 2].a() > 100);
        assert_eq!(img.pixels[5 * 10 + 5].a(), 0);
    }

    #[test]
    fn arcs_end_where_they_say() {
        let polys = flatten("M0 5A5 5 0 0 1 10 5Z");
        let last = polys[0].last().unwrap();
        assert!((last[0] - 10.0).abs() < 0.01 && (last[1] - 5.0).abs() < 0.01);
        // Sweeps through the top.
        assert!(polys[0].iter().any(|p| p[1] < 0.5));
    }
}
