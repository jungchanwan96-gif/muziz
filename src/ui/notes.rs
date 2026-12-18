#![cfg_attr(not(test), allow(dead_code))]

//! Release notes helpers and modal surface frame.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Stroke, Ui, vec2};

use super::widgets;
use crate::theme;

pub enum Block {
    Heading(String),
    Para(String),
    Bullet(String),
}

pub fn parse(md: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para = String::new();
    let flush = |para: &mut String, out: &mut Vec<Block>| {
        if !para.trim().is_empty() {
            out.push(Block::Para(para.trim().to_owned()));
        }
        para.clear();
    };
    for line in md.lines() {
        let t = line.trim();
        if t.is_empty() {
            flush(&mut para, &mut out);
        } else if t.starts_with('#') {
            flush(&mut para, &mut out);
            out.push(Block::Heading(t.trim_start_matches('#').trim().to_owned()));
        } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush(&mut para, &mut out);
            out.push(Block::Bullet(b.trim().to_owned()));
        } else if let (true, Some(Block::Bullet(b))) = (para.is_empty(), out.last_mut()) {
            // A wrapped bullet continues on the next line.
            b.push(' ');
            b.push_str(t);
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(t);
        }
    }
    flush(&mut para, &mut out);
    out
}

/// An inline run of text: bold or not, and the address it opens when it's a link.
#[derive(Debug, PartialEq)]
struct Span {
    text: String,
    bold: bool,
    link: Option<String>,
}

/// A bare address in the text: `http(s)://` up to the next space, without the
/// sentence's closing punctuation.
fn bare_url(s: &str) -> Option<usize> {
    if !(s.starts_with("https://") || s.starts_with("http://")) {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    let url = s[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"']);
    (url.len() > "https://".len()).then_some(url.len())
}

/// Inline spans. Links keep their text and their address; code loses its backticks.
fn spans(s: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut push = |t: &str, bold: bool, link: Option<&str>| match out.last_mut() {
        Some(prev) if prev.bold == bold && prev.link.is_none() && link.is_none() => prev.text.push_str(t),
        _ => out.push(Span { text: t.to_owned(), bold, link: link.map(str::to_owned) }),
    };
    let mut rest = s;
    let mut bold = false;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("**") {
            bold = !bold;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('`') {
            let end = r.find('`').unwrap_or(r.len());
            push(&r[..end], bold, None);
            rest = r.get(end + 1..).unwrap_or("");
        } else if let Some(r) = rest.strip_prefix('[')
            && let Some(close) = r.find("](")
            && let Some(end) = r[close..].find(')')
        {
            let url = r[close + 2..close + end].trim();
            let link = (url.starts_with("https://") || url.starts_with("http://")).then_some(url);
            push(&r[..close], bold, link);
            rest = &r[close + end + 1..];
        } else if let Some(n) = bare_url(rest) {
            push(&rest[..n], bold, Some(&rest[..n]));
            rest = &rest[n..];
        } else {
            let next = rest
                .char_indices()
                .skip(1)
                .find(|&(i, c)| matches!(c, '*' | '`' | '[') || (c == 'h' && bare_url(&rest[i..]).is_some()))
                .map_or(rest.len(), |(i, _)| i);
            push(&rest[..next], bold, None);
            rest = &rest[next..];
        }
    }
    out
}

fn plain(s: &str) -> String {
    spans(s).into_iter().map(|s| s.text).collect()
}

fn link_color() -> Color32 {
    if theme::light() { Color32::from_rgb(0, 102, 204) } else { Color32::from_rgb(62, 166, 255) }
}

/// The laid-out text and its links, as char ranges into it.
fn job(text: &str, size: f32, color: Color32, width: f32) -> (LayoutJob, Vec<(std::ops::Range<usize>, String)>) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut links = Vec::new();
    let mut at = 0;
    for s in spans(text) {
        let font = if s.bold { theme::semibold(size) } else { theme::regular(size) };
        let color = if s.link.is_some() { link_color() } else if s.bold { theme::text() } else { color };
        let n = s.text.chars().count();
        if let Some(url) = s.link {
            links.push((at..at + n, url));
        }
        at += n;
        job.append(&s.text, 0.0, TextFormat { font_id: font, color, line_height: Some(size * 1.5), ..Default::default() });
    }
    (job, links)
}

/// Lays out and paints the text at `pos` inside `rect`, and makes its links
/// clickable: a hand over one, an underline while hovered, and a click opens it.
fn rich_text(ui: &mut Ui, text: &str, size: f32, color: Color32, width: f32, rect: egui::Rect, pos: egui::Pos2) {
    let (job, links) = job(text, size, color, width);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos, g.clone(), color);
    if links.is_empty() {
        return;
    }
    // Each link's boxes, one per row it covers.
    let mut boxes: Vec<(usize, egui::Rect)> = Vec::new();
    let mut idx = 0;
    for row in &g.rows {
        for glyph in &row.row.glyphs {
            if let Some(l) = links.iter().position(|(r, _)| r.contains(&idx)) {
                let r = glyph.logical_rect().translate(row.pos.to_vec2() + pos.to_vec2());
                match boxes.last_mut() {
                    Some((pl, b)) if *pl == l && (b.center().y - r.center().y).abs() < 1.0 => *b = b.union(r),
                    _ => boxes.push((l, r)),
                }
            }
            idx += 1;
        }
        idx += usize::from(row.ends_with_newline);
    }
    let id = ui.scope_id().with(("notes-links", rect.min.x as i32, rect.min.y as i32));
    let resp = ui.interact(rect, id, egui::Sense::click());
    let Some(p) = resp.hover_pos() else { return };
    let Some(&(l, _)) = boxes.iter().find(|(_, b)| b.contains(p)) else { return };
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    for (_, b) in boxes.iter().filter(|(bl, _)| *bl == l) {
        let y = b.center().y + size * 0.55;
        ui.painter().line_segment([egui::pos2(b.left(), y), egui::pos2(b.right(), y)], Stroke::new(1.0, link_color()));
    }
    if resp.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(&links[l].1));
    }
}

/// The notes laid out like the release page: section headings, paragraphs, bullets.
#[cfg_attr(not(test), allow(dead_code))]
pub fn show(ui: &mut Ui, blocks: &[Block], size: f32) {
    let width = ui.available_width();
    let body = body_color();
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Heading(t) => {
                if i > 0 {
                    ui.add_space(12.0);
                }
                let g = widgets::galley(ui, &plain(t), theme::semibold(size + 1.0), theme::text(), width);
                ui.label(g);
                ui.add_space(4.0);
            }
            Block::Para(t) => {
                let h = ui.fonts_mut(|f| f.layout_job(job(t, size, body, width).0)).size().y;
                let (rect, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
                rich_text(ui, t, size, body, width, rect, rect.min);
                ui.add_space(6.0);
            }
            Block::Bullet(t) => {
                let h = ui.fonts_mut(|f| f.layout_job(job(t, size, body, width - 18.0).0)).size().y;
                let (rect, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
                let dot = egui::pos2(rect.left() + 6.0, rect.top() + size * 0.75);
                ui.painter().circle_filled(dot, 2.2, body);
                rich_text(ui, t, size, body, width - 18.0, rect, rect.min + vec2(18.0, 0.0));
                ui.add_space(4.0);
            }
        }
    }
}

/// The card's short list: feature headings and bullets (first sentence), up to
/// three, plus how many more there are. A "Fixes" heading isn't an item itself.
#[cfg_attr(not(test), allow(dead_code))]
pub fn summary(blocks: &[Block]) -> (Vec<String>, usize) {
    let mut items = Vec::new();
    for b in blocks {
        match b {
            Block::Heading(t) if !t.to_lowercase().starts_with("fix") => items.push(plain(t)),
            Block::Bullet(t) => {
                let t = plain(t);
                let first = t.find(". ").map_or(t.as_str(), |i| &t[..i]);
                items.push(first.trim_end_matches('.').to_owned());
            }
            _ => {}
        }
    }
    let more = items.len().saturating_sub(3);
    items.truncate(3);
    (items, more)
}

/// The notes' paragraphs and bullets.
fn body_color() -> Color32 {
    if theme::light() { theme::text() } else { Color32::from_gray(225) }
}

/// Lines between parts of the card.
fn rule_color() -> Color32 {
    if theme::light() { Color32::from_gray(222) } else { Color32::from_gray(44) }
}

pub(super) fn surface() -> egui::Frame {
    let look = &crate::preset::active().app;
    // A theme's own dialog fill; see-through only when what's behind is really frosted.
    let wanted = look.menu_look.dialog_alpha.unwrap_or(look.menu_look.alpha);
    let alpha = if look.glass.dialog.is_some() && crate::shader::glass_ready() { wanted } else { wanted.max(0.85) };
    let dark = crate::preset::hex(&look.menu_color).map_or(Color32::from_gray(28), |c| theme::with_alpha(c, alpha));
    egui::Frame::new()
        .fill(if theme::light() { theme::surface_fill() } else { dark })
        .stroke(if look.dialog_bottom_line { Stroke::NONE } else { Stroke::new(1.0, rule_color()) })
        .corner_radius(theme::menu_radius())
        .shadow(egui::epaint::Shadow { offset: [0, 24], blur: 70, spread: 0, color: theme::shade(0.55) })
}

fn hline(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, rule_color());
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD: &str = "## Uploads\n\nPick **files** or drop them.\n\n## Fixes\n\n- Mixes play again. They broke in 0.2.9.\n- Icons are `centred`\n  in their buttons.\n- See [the notes](https://example.com).\n";

    #[test]
    fn parses_release_markdown() {
        let b = parse(MD);
        assert!(matches!(&b[0], Block::Heading(t) if t == "Uploads"));
        assert!(matches!(&b[1], Block::Para(t) if t == "Pick **files** or drop them."));
        assert!(matches!(&b[4], Block::Bullet(t) if t == "Icons are `centred` in their buttons."));
        let sp = |t: &str, bold, link: Option<&str>| Span { text: t.into(), bold, link: link.map(Into::into) };
        assert_eq!(spans("Pick **files** now"), vec![sp("Pick ", false, None), sp("files", true, None), sp(" now", false, None)]);
        assert_eq!(plain("See [the notes](https://example.com)."), "See the notes.");
        assert_eq!(spans("See [the notes](https://example.com)."), vec![sp("See ", false, None), sp("the notes", false, Some("https://example.com")), sp(".", false, None)]);
        assert_eq!(
            spans("Join https://discord.gg/abc. Or http://x.io"),
            vec![sp("Join ", false, None), sp("https://discord.gg/abc", false, Some("https://discord.gg/abc")), sp(". Or ", false, None), sp("http://x.io", false, Some("http://x.io"))]
        );
        assert_eq!(spans("happy hours"), vec![sp("happy hours", false, None)]);
    }

    /// A click on a link in the notes, a written one or a bare address, opens it;
    /// a click on the text beside it doesn't.
    #[test]
    fn links_in_the_notes_open_when_clicked() {
        use egui::{Event, Modifiers, PointerButton, RawInput, Rect};
        let opened = |md: &str, dx: f32| {
            let ctx = egui::Context::default();
            let blocks = parse(md);
            let top = std::cell::Cell::new(egui::Pos2::ZERO);
            let frame = |events: Vec<Event>| {
                let raw = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(500.0, 300.0))), events, ..Default::default() };
                let mut out = ctx.run_ui(raw, |ui| {
                    top.set(ui.next_widget_position());
                    show(ui, &blocks, 14.0);
                });
                out.textures_delta.clear();
                out.platform_output.commands.into_iter().find_map(|c| match c {
                    egui::OutputCommand::OpenUrl(u) => Some(u.url),
                    _ => None,
                })
            };
            frame(vec![]);
            let at = top.get() + vec2(dx, 10.0);
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(vec![Event::PointerMoved(at)]);
            frame(vec![press(true)]);
            frame(vec![press(false)])
        };
        assert_eq!(opened("[Discord server](https://discord.gg/abc) is open", 10.0).as_deref(), Some("https://discord.gg/abc"));
        assert_eq!(opened("https://discord.gg/abc", 10.0).as_deref(), Some("https://discord.gg/abc"));
        assert_eq!(opened("- [Installer](https://example.com/a.exe) for Windows", 28.0).as_deref(), Some("https://example.com/a.exe"));
        assert_eq!(opened("Some words first, then [a link](https://example.com)", 10.0), None);
    }

    #[test]
    fn summary_takes_features_then_first_sentences() {
        let (items, more) = summary(&parse(MD));
        assert_eq!(items, vec!["Uploads", "Mixes play again", "Icons are centred in their buttons"]);
        assert_eq!(more, 1);
    }
}
