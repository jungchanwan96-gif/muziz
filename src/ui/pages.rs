//! Page bodies. Every page fades and slides in when navigated to.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

use egui::{Align2, Color32, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};

use super::arrive;
use super::widgets::{self, RowOpts, card, chip, h_scroll, h_scroll_cards, named, paint_cover, pill, shelf_arrows, shelf_header, shelf_header_action, track_row};
use super::find::{ListFind, Sort};
use super::row_drag::{self, RowDrag};
use super::{Action, App, LibTab, Page, Selection};
use crate::backend::{ArtistReleaseLoad, PlaylistSort, SearchResults, SearchSection, compact};
use crate::model::{Card, Link, ShelfAction, ShelfKind, ShelfMore, Target, Track};
use crate::theme::{self, icon};
use crate::ytm::Scope;

const CARD: f32 = 180.0;

pub fn page(app: &mut App, ui: &mut Ui, now: f64) {
    arrive::page(ui.ctx(), app.page_changed);
    let t = if theme::anim_off() { 1.0 } else { theme::ease_out(((now - app.page_changed) / theme::secs(0.32)) as f32) };
    let rise = app.look().app.page_rise_px * (1.0 - t);
    if rise > 0.0 {
        ui.add_space(rise);
    }
    if t < 1.0 {
        // The fade-in finishes even when nothing else is drawing frames.
        ui.ctx().request_repaint();
    }
    ui.set_opacity(0.15 + 0.85 * t);
    let page = app.page.clone();
    let insets = app.page_insets;
    if page == Page::Home && app.look().app.scrollbar_home_hidden {
        let bar = &mut ui.spacing_mut().scroll;
        (bar.dormant_handle_opacity, bar.active_handle_opacity, bar.interact_handle_opacity) = (0.0, 0.0, 0.0);
    }
    // Each page (each album, each search) keeps its own scroll position.
    // A search's Show all too, so closing it goes back to where the results were.
    let mut area = egui::ScrollArea::vertical().id_salt(("page", &page, app.search_all_shown())).auto_shrink(false);
    // At the window's right edge: clear of where it resizes the window.
    ui.spacing_mut().scroll.bar_outer_margin += super::titlebar::edge_inset();
    // Dev hook: YTM_SCROLL=<px> pins the page scroll, for screenshots of lower sections.
    if let Some(y) = super::dev_var("YTM_SCROLL").and_then(|v| v.parse::<f32>().ok()) {
        area = area.vertical_scroll_offset(y);
    }
    let out = area.show(ui, |ui| {
        ui.set_max_width((ui.available_width() - 20.0).max(0.0));
        ui.add_space(18.0 * (1.0 - t) + insets[0]);
        match &page {
            Page::Home => home(app, ui, now),
            Page::Explore => explore(app, ui, now),
            Page::Mood(p) => mood(app, ui, p, now),
            Page::Search(q) => search(app, ui, q, now),
            Page::Album(id) | Page::Playlist(id) => collection(app, ui, id, now),
            Page::Artist(id) => artist(app, ui, id, now),
            Page::Library(tab) => library(app, ui, *tab, now),
            Page::Settings => {}
            Page::Transfer => super::transfer::page(app, ui, now),
        }
        ui.add_space(40.0 + insets[1]);
    });
    app.page_scrolled = out.state.clamped_offset().y;
    selection_bar(app, ui.ctx(), &page, out.inner_rect);
    // Infinite scroll on home: fetch the next shelves when nearing the bottom.
    if page == Page::Home {
        let remaining = out.content_size.y - (out.state.clamped_offset().y + out.inner_rect.height());
        if let Some(h) = &mut app.home {
            // A failed fetch reports nothing (it's a quiet request): allow a retry later.
            if h.loading_more.is_some_and(|t| now - t > 20.0) {
                h.loading_more = None;
            }
            if remaining < 700.0 && h.loading_more.is_none()
                && let Some(token) = h.continuation.clone()
            {
                h.loading_more = Some(now);
                app.backend.request(crate::backend::Req::HomeMore(token));
            }
        }
    }
}

/// What every song row needs from the app, gathered once per frame.
pub(super) struct Rows {
    current: widgets::PlayingSong,
    playing: bool,
    accent: Color32,
    now: f64,
    hide_explicit: bool,
    replays: bool,
}

impl Rows {
    pub(super) fn new(app: &App, now: f64) -> Self {
        Self {
            current: app.playing_song(),
            playing: app.audio.status.playing.load(Ordering::Relaxed),
            accent: app.accent_color(),
            now,
            hide_explicit: app.hide_explicit,
            replays: app.click_replays(),
        }
    }

    /// Rows a click doesn't play from as a list (the queue, Related): the song playing keeps its bars.
    pub(super) fn without_replay(mut self) -> Self {
        self.replays = false;
        self
    }

    /// `t` is listed: it isn't an explicit song while those are hidden.
    pub(super) fn shows(&self, t: &Track) -> bool {
        !(self.hide_explicit && t.explicit)
    }

    pub(super) fn opts(&self, liked: &HashSet<String>, t: &Track, number: Option<usize>, show_album: bool) -> RowOpts {
        RowOpts {
            number,
            show_album,
            plays_col: t.plays.is_some(),
            current: self.current.is(&t.id),
            playing: self.playing,
            accent: self.accent,
            time: self.now,
            liked: liked.contains(&t.id) || t.stands_for.as_deref().is_some_and(|s| liked.contains(s)),
            added: None,
            pick: false,
            selected: None,
            remove: None,
            queue_remove: None,
            album_artists: false,
            replays: self.replays && self.current.is(&t.id),
        }
    }
}

/// A page's data hasn't arrived: shimmering placeholders while it loads, a retry if the
/// request failed.
fn placeholder(app: &mut App, ui: &mut Ui, now: f64, rows: usize, card: f32) {
    if app.load_failed {
        // Offline: asked again quietly, less often the longer it lasts; reachable, it loads (#366).
        if app.offline {
            let mut next = *app.online_check.get_or_insert(now + app.online_wait);
            if now >= next {
                app.online_wait = (app.online_wait * 2.0).min(super::ONLINE_WAIT_MOST);
                next = now + app.online_wait;
                app.online_check = Some(next);
                app.backend.request(crate::backend::Req::Reachable);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.1)));
        }
        if app.offline {
            offline(app, ui);
            return;
        }
        ui.add_space(40.0);
        ui.add(egui::Label::new(RichText::new(crate::tr!("nav-load-failed")).color(theme::text_dim())).wrap());
        ui.add_space(12.0);
        if pill(ui, crate::tr!("ui-try-again"), None, false).clicked() {
            app.refresh();
        }
    } else {
        widgets::skeleton(ui, now, rows, card);
    }
}

/// A page that couldn't load because YouTube Music can't be reached: a centered block
/// that says so, with a retry and the way to the songs that still play. In the middle of
/// what's seen of the page, by the block's height last frame (it wraps with the width).
fn offline(app: &mut App, ui: &mut Ui) {
    let height_id = ui.scope_id().with("offline-height");
    let height = ui.ctx().data(|d| d.get_temp::<f32>(height_id)).unwrap_or(200.0);
    let room = ui.clip_rect().bottom() - app.page_insets[1] - ui.cursor().top();
    ui.add_space(((room - height) / 2.0).max(24.0));
    let top = ui.cursor().top();
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        super::vector::lucide(ui, super::vector::WIFI_OFF, rect.center(), 56.0, theme::text_dim());
        ui.add_space(18.0);
        let heading = if crate::proxy::in_use() { crate::tr!("nav-offline-proxy") } else { crate::tr!("nav-offline") };
        ui.label(RichText::new(heading).font(theme::bold(20.0)).color(theme::text()));
        ui.add_space(8.0);
        ui.add(egui::Label::new(RichText::new(super::offline_text(false)).color(theme::text_dim())).wrap());
    });
    ui.add_space(20.0);
    let (retry, downloads) = (crate::tr!("ui-try-again"), LibTab::Downloads.label());
    let gap = 8.0 + ui.spacing().item_spacing.x;
    let row = widgets::pill_width(ui, retry, None) + gap + widgets::pill_width(ui, downloads, Some(icon::DOWNLOAD));
    let bottom = ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - row) / 2.0).max(0.0));
        if pill(ui, retry, None, false).clicked() {
            app.refresh();
        }
        ui.add_space(8.0);
        if pill(ui, downloads, Some(icon::DOWNLOAD), false).clicked() {
            app.go(Page::Library(LibTab::Downloads));
        }
    }).response.rect.bottom();
    if (bottom - top - height).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(height_id, bottom - top));
        ui.ctx().request_repaint();
    }
}

/// A page's main Play button. Shows Pause while this page's album / playlist / artist
/// is playing, and toggles instead of restarting when it's already loaded.
fn play_pill(ui: &mut Ui, acts: &mut Vec<Action>, target: &Target, tracks: &[Track], find: &ListFind, page: &Page) {
    let active = widgets::active_state(ui, target);
    let (label, glyph) = if active == Some(true) { (crate::tr!("ui-pause"), icon::PAUSE) } else { (crate::tr!("ui-play"), icon::PLAY) };
    // Under the button, placed once the button has said where it is.
    let shadow_at = ui.painter().add(egui::Shape::Noop);
    let resp = pill(ui, label, Some(glyph), true);
    if let Some([y, blur, a]) = crate::preset::active().app.header_play_shadow {
        let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
        let s = egui::epaint::Shadow { offset: [0, y as i8], blur: blur as u8, spread: 0, color: theme::with_alpha(accent, a) };
        ui.painter().set(shadow_at, s.as_shape(resp.rect, egui::CornerRadius::same((resp.rect.height() / 2.0) as u8)));
    }
    if resp.clicked() {
        if active.is_some() {
            acts.push(Action::TogglePlay);
        } else if !tracks.is_empty() {
            acts.push(play_all(find, page, tracks));
        }
    }
}

/// A list's Play button: all of it from the top, in the order it's sorted on `page`.
fn play_all(find: &ListFind, page: &Page, tracks: &[Track]) -> Action {
    match find.sorted(page, tracks) {
        Some(order) => Action::PlayFound(order.iter().map(|&i| tracks[i].clone()).collect(), 0),
        None => Action::Play(tracks.to_vec(), 0),
    }
}

fn card_row(ui: &mut Ui, id: &str, title: &str, cards: &[Card], acts: &mut Vec<Action>) {
    release_card_row(ui, id, title, cards, acts, false);
}

fn release_card_row(ui: &mut Ui, id: &str, title: &str, cards: &[Card], acts: &mut Vec<Action>, more: bool) -> bool {
    if cards.is_empty() {
        return false;
    }
    let g = arrive::group(ui, id);
    let (l, r) = arrive::item(ui, g, 0, 10.0, |ui| shelf_header(ui, title, None, None, Some(shelf_arrows(ui, id, more))));
    let nudge = r as i32 - l as i32;
    let card_refs: Vec<&Card> = cards.iter().collect();
    h_scroll_cards(ui, id, nudge, &card_refs, CARD, theme::SPACE_CARD, |ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_CARD;
        for (i, c) in cards.iter().enumerate() {
            arrive::item(ui, g, 1 + i, 16.0, |ui| card(ui, c, CARD, false, None, acts));
        }
    }).1
}

fn trigger_shelf_more(more: Option<&ShelfMore>, tracks: Option<&[&Track]>, acts: &mut Vec<Action>) {
    match more.map(|m| &m.action) {
        Some(ShelfAction::PlaySongs) | None => {
            if let Some(ts) = tracks
                && !ts.is_empty()
            {
                acts.push(Action::Play(ts.iter().map(|t| (*t).clone()).collect(), 0));
            }
        }
        Some(ShelfAction::PlayTarget(t)) => {
            if let Some(ts) = tracks
                && !ts.is_empty()
            {
                acts.push(Action::Play(ts.iter().map(|t| (*t).clone()).collect(), 0));
            } else {
                acts.push(Action::PlayCollection(t.clone(), false));
            }
        }
        Some(ShelfAction::Open(t)) => acts.push(Action::Open(t.clone())),
        Some(ShelfAction::History) => acts.push(Action::Go(Page::Library(LibTab::History))),
        Some(ShelfAction::Playlists) => acts.push(Action::Go(Page::Library(LibTab::Playlists))),
        Some(ShelfAction::Explore) => acts.push(Action::Go(Page::Explore)),
        Some(ShelfAction::Mood(params)) => acts.push(Action::Go(Page::Mood(params.clone()))),
    }
}

/// Songs laid out in columns of `rows`, scrolling sideways (Quick picks, Trending songs).
/// Clicking a song starts its radio; the header pill plays all or opens its Innertube action.
#[allow(clippy::too_many_arguments)]
fn song_grid(ui: &mut Ui, rows_ctx: &Rows, liked: &HashSet<String>, acts: &mut Vec<Action>, id: &str, title: &str, strap: Option<&str>, tracks: &[Track], rows: usize, more_scroll: bool, header_more: Option<&ShelfMore>) -> bool {
    let tracks: Vec<&Track> = tracks.iter().filter(|t| rows_ctx.shows(t)).collect();
    let action_label = (!tracks.is_empty()).then(|| header_more.map(|m| m.label.as_str()).unwrap_or_else(|| crate::tr!("nav-play-all")));
    let g = arrive::group(ui, id);
    let ((l, r), play_all) = arrive::item(ui, g, 0, 10.0, |ui| shelf_header_action(ui, title, strap, None, Some(shelf_arrows(ui, id, more_scroll)), action_label));
    if play_all {
        trigger_shelf_more(header_more, Some(&tracks), acts);
    }
    let nudge = r as i32 - l as i32;
    // Columns of about 360 that fill the width exactly, as the shelf shows whole ones only.
    let avail = ui.available_width();
    let cols = ((avail + 16.0) / (360.0 + 16.0)).round().max(1.0);
    let col_w = ((avail + 16.0) / cols - 16.0).max(1.0);
    let mut picked = None;
    let (_, reached_end) = h_scroll(ui, id, nudge, tracks.len().div_ceil(rows.max(1)), col_w, 16.0, |ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for (c, col) in tracks.chunks(rows.max(1)).enumerate() {
            ui.allocate_ui(vec2(col_w, rows as f32 * 60.0), |ui| {
                ui.set_width(col_w);
                ui.vertical(|ui| {
                    for (i, t) in col.iter().enumerate() {
                        let o = rows_ctx.opts(liked, t, None, false);
                        if arrive::item(ui, g, 1 + c + i, 10.0, |ui| track_row(ui, t, &o, acts)).clicked() {
                            picked = Some(c * rows + i);
                        }
                    }
                });
            });
        }
    });
    if let Some(i) = picked {
        acts.push(Action::Open(Target::Song(Track::clone(tracks[i]))));
    }
    reached_end
}

/// Top Artists chart laid out in horizontal columns of `rows` (same Liquid Glass grid rhythm
/// as `song_grid`), matching Muziz's Explore aesthetic with rank trend indicators.
fn chart_artist_grid(ui: &mut Ui, acts: &mut Vec<Action>, id: &str, title: &str, artists: &[crate::ytm::ChartArtist], rows: usize) {
    let g = arrive::group(ui, id);
    let ((l, r), _) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, None, None, Some(shelf_arrows(ui, id, false)), None)
    });
    let nudge = r as i32 - l as i32;
    let avail = ui.available_width();
    let cols = ((avail + 16.0) / (360.0 + 16.0)).round().max(1.0);
    let col_w = ((avail + 16.0) / cols - 16.0).max(1.0);
    let row_h = crate::preset::active().app.row_look.height + ui.spacing().item_spacing.y;
    let mut opened: Option<String> = None;
    h_scroll(ui, id, nudge, artists.len().div_ceil(rows.max(1)), col_w, 16.0, |ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for (c, col) in artists.chunks(rows.max(1)).enumerate() {
            ui.allocate_ui(vec2(col_w, rows as f32 * row_h), |ui| {
                ui.set_width(col_w);
                ui.vertical(|ui| {
                    for (i, a) in col.iter().enumerate() {
                        if arrive::item(ui, g, 1 + c + i, 10.0, |ui| widgets::chart_artist_row(ui, a)).clicked() {
                            opened = Some(a.id.clone());
                        }
                    }
                });
            });
        }
    });
    if let Some(artist_id) = opened {
        acts.push(Action::Open(Target::Artist(artist_id)));
    }
}

/// Where a song list lives: the page its selection belongs to, and whether it's your own
/// playlist (so songs can be taken out of it).
struct ListCtx<'a> {
    sel: &'a mut Selection,
    find: &'a ListFind,
    drag: &'a mut Option<RowDrag>,
    /// Rows can be dragged into another order.
    movable: bool,
    page: &'a Page,
    own: bool,
    /// An album's own artists: rows by just them leave their artist line out.
    album_artists: &'a [Link],
}

/// A song is by the album's own artists (in any order), so its row needn't name them:
/// only features, compilations and the like show who's on each song. The same artist is
/// the same profile where both are linked, else the same name (in any case).
fn by_album_artists(song: &[Link], album: &[Link]) -> bool {
    let same = |a: &Link, b: &Link| match (&a.id, &b.id) {
        (Some(x), Some(y)) => x == y,
        _ => a.name.to_lowercase() == b.name.to_lowercase(),
    };
    !album.is_empty() && song.len() == album.len() && song.iter().all(|a| album.iter().any(|b| same(a, b)))
}

/// A long song list; only the rows on screen are built. Clicking one plays `tracks` from it,
/// or picks it while selecting: Ctrl-click picks one song, Shift-click a run of them.
#[allow(clippy::too_many_arguments)]
fn list(ui: &mut Ui, rows: &Rows, liked: &HashSet<String>, tracks: &[Track], show_album: bool, number: impl Fn(usize, &Track) -> Option<usize>, cx: ListCtx, acts: &mut Vec<Action>) {
    let ListCtx { sel, find, drag, movable, page, own, album_artists } = cx;
    let shown = find.rows(page, tracks);
    let selecting = sel.on(page);
    let mods = ui.input(|i| i.modifiers);
    let plays_col = tracks.iter().any(|t| t.plays.is_some());
    // Only the whole list in its own order has an order to change. Hidden explicit songs
    // aside: rows are dragged among the ones on show, then counted back in the whole list.
    let reordered = find.reordered(page);
    let movable = movable && !selecting && !find.searching(page) && !reordered;
    let n = shown.as_ref().map_or(tracks.len(), Vec::len);
    // Rows on show changing mid-drag (find typed into) make it another list: the drag ends.
    let (drag_list, top) = (egui::Id::unique(("list", page)).with(&shown), ui.cursor().top());
    let g = arrive::group(ui, ("list", page));
    widgets::visible_rows(ui, n, |ui, k| {
        let i = shown.as_ref().map_or(k, |s| s[k]);
        let t = &tracks[i];
        // Keyed on the song as well as the place: a song's open menu closes when the order
        // changes under it, instead of turning into another song's.
        ui.push_id(&t.id, |ui| {
            // Any song can be dragged onto a playlist in the sidebar.
            row_drag::grip(ui, drag, drag_list, k, t);
            let o = RowOpts {
                selected: selecting.then(|| sel.rows.contains(&i)),
                remove: own.then_some(widgets::PlaylistRemove::PageRow(i)),
                plays_col,
                album_artists: by_album_artists(&t.artists, album_artists),
                ..rows.opts(liked, t, number(i, t), show_album)
            };
            if arrive::item(ui, g, k, 10.0, |ui| track_row(ui, t, &o, acts)).clicked() {
                if selecting || mods.command || mods.shift {
                    // A run of picks is of the rows on show, in their order on screen.
                    sel.pick(page, i, mods.shift, shown.as_deref());
                } else if let Some(s) = shown.as_ref().filter(|_| reordered || find.searching(page)) {
                    // What's on show plays, in its order. (Hidden explicit songs alone: the queue
                    // leaves those out.)
                    acts.push(Action::PlayFound(s.iter().map(|&r| tracks[r].clone()).collect(), k));
                } else {
                    acts.push(Action::Play(tracks.to_vec(), i));
                }
            }
        });
    });
    if !movable {
        row_drag::carry(ui, drag, drag_list);
    } else if let Some(d) = row_drag::feedback(ui, drag, drag_list, row_drag::Rows { top, first: 0, lowest: 0, end: n, accent: rows.accent, spaced: None }) {
        // Past the last row on show is the end of the whole list.
        let whole = |r: usize| shown.as_ref().map_or(r, |s| s.get(r).copied().unwrap_or(tracks.len()));
        acts.push(Action::PlaylistMove { from: whole(d.from), gap: whole(d.gap), id: d.id });
    }
}

/// The Sort button and the box that narrow a page's song list, against the right edge of
/// its row of buttons.
fn find_box_right(ui: &mut Ui, find: &mut ListFind, sel: &mut Selection, page: &Page, tracks: &[Track]) {
    find_tools(ui, find, sel, page, tracks, &[], false, false, &mut Vec::new(), true);
}

/// The Sort button, then the find box; `right`: against the right edge of the row. Your own
/// playlist (`saved` has its orders) gets YouTube Music's Sort, the rest the app's own;
/// `busy`: it can't be sorted for now; `sorting`: because a sort of it is under way.
#[allow(clippy::too_many_arguments)]
fn find_tools(ui: &mut Ui, find: &mut ListFind, sel: &mut Selection, page: &Page, tracks: &[Track], saved: &[PlaylistSort], busy: bool, sorting: bool, acts: &mut Vec<Action>, right: bool) {
    let layout = if right { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
    // A row of its own height: on a line of its own (under the page's buttons) the rest of
    // the page's height would be taken, with the row centred in it.
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), layout, |ui| {
        if right {
            find_field(ui, find, sel, page, tracks);
        }
        match page {
            Page::Playlist(id) if !saved.is_empty() => saved_sort_pill(ui, find, page, id, saved, busy, sorting, acts),
            _ => sort_pill(ui, find, page),
        }
        if !right {
            find_field(ui, find, sel, page, tracks);
        }
    });
}

/// What's looked for changing leaves no picks behind that can't be seen.
fn find_field(ui: &mut Ui, find: &mut ListFind, sel: &mut Selection, page: &Page, tracks: &[Track]) {
    if find.show(ui, page, tracks) && sel.page.as_ref() == Some(page) {
        sel.rows.clear();
        sel.anchor = None;
    }
}

/// The room [`sort_pill`] takes, at its widest.
const SORT_W: f32 = 199.0;

/// The orders `page`'s list can be shown in, its own order first. None for an album, which
/// keeps its track order.
fn sort_options(page: &Page) -> Vec<(Sort, &'static str)> {
    // Lists that come newest first can turn around. Loading YouTube Music's own sorts just to
    // look can't be used: past the first 100 songs its pages come back unsorted. (Your own
    // playlists use its menu instead, which saves the order: see `saved_sort_pill`.)
    let (own, newest_first) = match page {
        Page::Playlist(id) if id == super::LIKED_MUSIC => (crate::tr!("ui-recently-liked"), true),
        Page::Playlist(_) => (crate::tr!("ui-custom-order"), false),
        Page::Library(LibTab::Songs) => (crate::tr!("ui-recently-liked"), true),
        Page::Library(LibTab::Saved) => (crate::tr!("ui-recently-added"), true),
        Page::Library(LibTab::History) => (crate::tr!("ui-recently-played"), true),
        Page::Library(LibTab::Uploads) => (crate::tr!("ui-recently-added"), true),
        Page::Library(LibTab::Downloads) => (crate::tr!("ui-newest-first"), true),
        Page::Library(LibTab::Playlists | LibTab::Albums | LibTab::Artists | LibTab::Podcasts) => return vec![(Sort::Default, crate::tr!("ui-recent")), (Sort::Title, "A–Z"), (Sort::TitleDesc, "Z–A")],
        _ => return Vec::new(),
    };
    let mut options = vec![(Sort::Default, own)];
    if newest_first {
        options.push((Sort::Reversed, crate::tr!("ui-oldest-first")));
    }
    options.extend([(Sort::Title, crate::tr!("ui-title")), (Sort::Artist, crate::tr!("ui-artist")), (Sort::Album, crate::tr!("ui-album")), (Sort::Duration, crate::tr!("ui-duration"))]);
    options
}

/// A list's Sort button, with its orders in a menu. Away while the list is still coming in.
fn sort_pill(ui: &mut Ui, find: &mut ListFind, page: &Page) {
    let options = sort_options(page);
    if options.is_empty() || find.holding(page) {
        return;
    }
    let now = find.sort(page);
    let label = match options.iter().find(|(s, _)| *s == now && now != Sort::Default) {
        Some((_, name)) => tr!("ui-sort-by", name = *name),
        None => crate::tr!("ui-sort").to_owned(),
    };
    let resp = pill(ui, &label, Some(icon::SORT_TUNE), false);
    widgets::menu_popup(&resp).show(|ui| {
        widgets::menu_body(ui, 190.0);
        for (s, name) in options {
            if widgets::menu_choice(ui, name, s == now) {
                find.set_sort(page, s);
            }
        }
    });
}

/// Your own playlist's Sort button: YouTube Music's orders, saved to the playlist as there,
/// which then loads again in the new order. Away while the list is still coming in.
#[allow(clippy::too_many_arguments)]
fn saved_sort_pill(ui: &mut Ui, find: &mut ListFind, page: &Page, id: &str, saved: &[PlaylistSort], busy: bool, sorting: bool, acts: &mut Vec<Action>) {
    if find.holding(page) {
        return;
    }
    // It comes in the order picked here: none of the app's own sorts on top.
    if find.sort(page) != Sort::Default {
        find.set_sort(page, Sort::Default);
    }
    // One sort at a time: what's ticked is stale until the playlist has loaded again.
    let label = match saved.iter().find(|s| s.on && !s.manual) {
        _ if sorting => crate::tr!("ui-sorting").to_owned(),
        Some(s) => tr!("ui-sort-by", name = s.name.as_str()),
        None => crate::tr!("ui-sort").to_owned(),
    };
    let resp = ui.add_enabled_ui(!busy, |ui| pill(ui, &label, Some(icon::SORT_TUNE), false)).inner;
    widgets::menu_popup(&resp).show(|ui| {
        widgets::menu_body(ui, 190.0);
        for s in saved {
            if widgets::menu_choice(ui, &s.name, s.on) && !s.on {
                acts.push(Action::SortPlaylist(id.to_owned(), s.actions.clone()));
            }
        }
    });
}

/// A list page's "Select" button: turns select mode on and off.
fn select_pill(ui: &mut Ui, sel: &mut Selection, page: &Page) {
    let on = sel.on(page);
    if pill(ui, if on { crate::tr!("ui-done") } else { crate::tr!("ui-select") }, Some(icon::LIST_CHECKS), false).clicked() {
        if on { sel.clear() } else { sel.start(page) }
    }
}

/// The songs a page lists, and whether they're your own playlist's.
fn selectable<'a>(app: &'a App, page: &Page) -> Option<(&'a [Track], bool)> {
    match page {
        Page::Album(id) | Page::Playlist(id) => {
            app.opened(id).map(|o| &o.c).map(|c| (c.tracks.as_slice(), app.logged_in && c.owned && !c.is_album))
        }
        Page::Library(LibTab::Songs) => app.opened(super::LIKED_MUSIC).map(|o| (o.c.tracks.as_slice(), false)),
        Page::Library(LibTab::Saved) => app.opened(super::LIBRARY_SONGS).map(|o| (o.c.tracks.as_slice(), false)),
        Page::Library(LibTab::History) => app.history.as_deref().map(|h| (h, false)),
        Page::Library(LibTab::Uploads) => app.uploads.as_deref().map(|u| (u, false)),
        Page::Library(LibTab::Downloads) => app.downloads.as_deref().map(|d| (d, false)),
        _ => None,
    }
}

/// While selecting: a bar floating over the bottom of the page with what to do with the picks.
fn selection_bar(app: &mut App, ctx: &egui::Context, page: &Page, area: Rect) {
    if !app.selection.on(page) {
        return;
    }
    let Some((tracks, own)) = selectable(app, page) else { return };
    // With a list narrowed by find, "all" is what's on show.
    let shown = app.find.rows(page, tracks);
    let n = shown.as_ref().map_or(tracks.len(), Vec::len);
    // In the order on screen.
    let picked: Vec<Track> = match &shown {
        Some(s) => s.iter().filter(|i| app.selection.rows.contains(i)).map(|&i| tracks[i].clone()).collect(),
        None => app.selection.rows.iter().filter_map(|&i| tracks.get(i).cloned()).collect(),
    };
    let all = !picked.is_empty() && picked.len() == n;
    let all_liked = !picked.is_empty() && picked.iter().all(|t| app.liked.contains(&t.id));
    let unlike_target = all_liked.then(|| egui::Id::unique((page, picked.iter().map(|track| (&track.id, &track.stands_for)).collect::<Vec<_>>())));
    // Labelled buttons when there's room, icons with tooltips when the window is narrow.
    let wide = area.width() > 820.0;
    let button = |ui: &mut Ui, label: &str, glyph: char, primary: bool| {
        if wide { pill(ui, label, Some(glyph), primary) } else { widgets::icon_button(ui, glyph, 18.0, label, false) }
    };
    let mut acts = Vec::new();
    let mut toggle_all = false;
    let mut done = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    egui::Area::new(egui::Id::unique("selection-bar"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        // Above a floating player bar the page runs under.
        .fixed_pos(pos2(area.center().x, area.bottom() - 18.0 - app.page_insets[1]))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::menu_fill_solid())
                .corner_radius(ui.visuals().menu_corner_radius)
                .inner_margin(egui::Margin { left: 20, right: 10, top: 8, bottom: 8 })
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: theme::shade(0.45) })
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let count = if picked.is_empty() { crate::tr!("ui-select-songs").to_owned() } else { tr!("ui-selected-count", count = picked.len()) };
                        ui.label(RichText::new(count).font(theme::semibold(14.0)).color(theme::text()));
                        ui.add_space(10.0);
                        if !picked.is_empty() {
                            if button(ui, crate::tr!("ui-add-playlist"), icon::LIST_PLUS, true).clicked() {
                                acts.push(Action::AddToPlaylist(picked.clone()));
                            }
                            if own && button(ui, crate::tr!("ui-remove-playlist"), icon::TRASH_2, false).clicked() {
                                acts.push(Action::RemoveFromPlaylist(app.selection.rows.iter().copied().collect()));
                            }
                            let rate = match unlike_target {
                                Some(target) => widgets::unlike_pill(ui, crate::tr!("ui-unlike"), wide, target),
                                None => button(ui, crate::tr!("ui-like"), icon::HEART, false).clicked(),
                            };
                            if rate {
                                acts.push(Action::LikeMany(picked.clone(), !all_liked));
                            }
                            if button(ui, crate::tr!("ui-add-queue"), icon::LIST_MUSIC, false).clicked() {
                                acts.extend(picked.iter().cloned().map(Action::Enqueue));
                            }
                            if !matches!(page, Page::Library(LibTab::Downloads)) && button(ui, crate::tr!("settings-download"), icon::DOWNLOAD, false).clicked() {
                                acts.push(Action::DownloadMany(None, String::new(), Some(picked.clone())));
                            }
                        }
                        toggle_all = button(ui, if all { crate::tr!("ui-select-none") } else { crate::tr!("ui-select-all") }, icon::LIST_CHECKS, false).clicked();
                        done |= widgets::icon_button(ui, icon::X, 18.0, crate::tr!("ui-done-selecting"), false).clicked();
                    });
                });
        });
    if toggle_all {
        let page = page.clone();
        app.selection.start(&page);
        if !all {
            app.selection.rows = shown.map_or_else(|| (0..n).collect(), |s| s.into_iter().collect());
        }
    }
    if done || !acts.is_empty() {
        app.selection.clear();
    }
    app.actions.extend(acts);
}

// ------------------------------------------------------------------ home

fn home(app: &mut App, ui: &mut Ui, now: f64) {
    if let Some(h) = &app.home
        && !h.chips.is_empty()
    {
        ui.add_space(theme::SPACE_SM);
        let g = arrive::group(ui, "home-chips");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_SM, theme::SPACE_SM);
            for (i, c) in h.chips.iter().enumerate() {
                if arrive::item(ui, g, i, 6.0, |ui| chip(ui, browse_label(&c.title), c.selected)).clicked() {
                    let params = if c.selected { None } else { c.params.clone() };
                    app.actions.push(Action::HomeChip(params));
                }
            }
        });
    }
    // A refresh keeps showing the current feed; the skeleton is only for an empty one.
    if app.home.as_ref().is_none_or(|h| app.home_loading && h.shelves.is_empty()) {
        placeholder(app, ui, now, 3, CARD);
        return;
    }
    let rows = Rows::new(app, now);
    let Some(h) = &app.home else { return };
    if h.shelves.is_empty() {
        ui.add_space(40.0);
        ui.label(RichText::new(crate::tr!("nav-empty")).color(theme::text_dim()));
    }
    let mut more_picks = None;
    let picks = crate::model::quick_picks(&h.shelves, app.locale.hl);
    // Each chip's feed scrolls on its own.
    let chip = h.chips.iter().find(|c| c.selected).map(|c| c.title.as_str());
    // Hard-pin MY MUZIZ (quick picks) to render first at the very top of Home even on cached feeds.
    let render_order: Vec<usize> = picks
        .into_iter()
        .chain((0..h.shelves.len()).filter(|&i| Some(i) != picks))
        .collect();
    // Inject "Nghệ sĩ hàng đầu" squarely in the middle of the Home feed (between other blocks).
    let home_top_artists: Option<Vec<crate::ytm::ChartArtist>> = chip
        .is_none()
        .then(|| app.explore.as_ref().map(|e| e.top_artists.clone()))
        .flatten()
        .filter(|a| !a.is_empty());
    let visible_count = render_order
        .iter()
        .filter(|&&i| {
            let s = &h.shelves[i];
            if picks != Some(i) && app.hidden_home.contains(&s.title) {
                return false;
            }
            match &s.kind {
                ShelfKind::Cards(cards) => cards.iter().any(|c| !matches!(&c.target, Target::Song(t) if !rows.shows(t))),
                ShelfKind::Songs { tracks, .. } => !tracks.is_empty(),
            }
        })
        .count();
    let artists_insert_after = if visible_count <= 1 {
        visible_count
    } else {
        (visible_count / 2).clamp(1, 3)
    };
    let mut rendered_blocks = 0usize;
    let mut artists_shown = false;
    for i in render_order {
        let s = &h.shelves[i];
        if picks != Some(i) && app.hidden_home.contains(&s.title) {
            continue;
        }
        let id = format!("{:?}", ("home", i, &s.title, chip));
        let title = home_label(&s.title);
        match &s.kind {
            ShelfKind::Cards(cards) => {
                let cards: Vec<&Card> = cards.iter().filter(|c| !matches!(&c.target, Target::Song(t) if !rows.shows(t))).collect();
                if cards.is_empty() {
                    continue;
                }
                let (strap, thumb) = if s.own { (None, None) } else { (s.strapline.as_deref(), s.strap_thumb.as_deref()) };
                if s.speed_dial {
                    speed_dial_shelf(ui, &app.liked, &mut app.actions, &id, title, strap, thumb, &cards, s.more.as_ref());
                } else if is_new_releases_shelf(&s.title) || is_new_releases_shelf(title) {
                    super::shelf3d::coverflow_cards_3d(ui, &app.liked, &mut app.actions, &id, title, strap, thumb, &cards, s.more.as_ref(), now);
                } else if is_daily_music_shelf(&s.title) || is_daily_music_shelf(title) {
                    super::shelf3d::book_flip_cards_3d(ui, &app.liked, &mut app.actions, &id, title, strap, thumb, &cards, s.more.as_ref(), now);
                } else {
                    cards_shelf(ui, &app.liked, &mut app.actions, &id, title, strap, thumb, &cards, s.more.as_ref());
                }
            }
            ShelfKind::Songs { tracks, rows: n } => {
                let more = picks == Some(i) && !h.picks_loading && !h.picks_expanded;
                let playing_tint = app.current().map(|_| app.accent);
                let reached_end = if picks == Some(i) {
                    super::shelf3d::quick_picks_3d(
                        ui,
                        &rows,
                        &app.liked,
                        &mut app.actions,
                        &id,
                        title,
                        s.strapline.as_deref(),
                        tracks,
                        more,
                        s.more.as_ref(),
                        playing_tint,
                        now,
                    )
                } else {
                    song_grid(ui, &rows, &app.liked, &mut app.actions, &id, title, s.strapline.as_deref(), tracks, *n, more, s.more.as_ref())
                };
                if reached_end && more && tracks.len() < 60 {
                    more_picks = tracks.iter().rev().find(|t| !crate::model::is_external_id(&t.id)).map(|t| t.id.clone());
                }
            }
        }
        rendered_blocks += 1;
        if !artists_shown
            && rendered_blocks == artists_insert_after
            && let Some(artists) = &home_top_artists
        {
            chart_artist_grid(ui, &mut app.actions, "home-top-artists", "Nghệ sĩ hàng đầu", artists, 4);
            artists_shown = true;
        }
    }
    if !artists_shown
        && let Some(artists) = &home_top_artists
    {
        chart_artist_grid(ui, &mut app.actions, "home-top-artists", "Nghệ sĩ hàng đầu", artists, 4);
    }
    let loading_more = h.loading_more.is_some();
    if let Some(seed) = more_picks
        && let Some(h) = &mut app.home
    {
        h.picks_loading = true;
        app.backend.request(crate::backend::Req::MoreQuickPicks(seed));
    }
    if loading_more {
        widgets::skeleton(ui, now, 1, CARD);
    }
}

/// Whether a Home card shelf is "New albums & singles" ("Đĩa nhạc và đĩa đơn mới phát hành"),
/// rendered with the 3D rounded Coverflow carousel.
fn is_new_releases_shelf(title: &str) -> bool {
    let low = title.to_lowercase();
    low.contains("đĩa nhạc và đĩa đơn mới phát hành")
        || low.contains("đĩa nhạc mới phát hành")
        || low.contains("bản phát hành mới")
        || low.contains("new albums")
        || low.contains("new releases")
}

/// Whether a Home card shelf is "Nhạc mới mỗi ngày" / "New music daily" / "Daily discover",
/// rendered with the 3D Open-Book page-flip carousel.
fn is_daily_music_shelf(title: &str) -> bool {
    let low = title.to_lowercase();
    low.contains("nhạc mới mỗi ngày")
        || low.contains("nhạc mới hàng ngày")
        || low.contains("khám phá mỗi ngày")
        || low.contains("new music daily")
        || low.contains("daily discover")
        || low.contains("fresh finds")
}

/// A Home section's title as Home shows it.
fn home_label(title: &str) -> &str {
    match title {
        "Listen again" => tr!("nav-listen-again"),
        "Quick picks" => tr!("nav-quick-picks"),
        "Your mixes" => tr!("nav-your-mixes"),
        _ => browse_label(title),
    }
}

/// Cards scrolling sideways under a shelf's title.
#[allow(clippy::too_many_arguments)]
fn cards_shelf(ui: &mut Ui, liked: &HashSet<String>, acts: &mut Vec<Action>, id: &str, title: &str, strap: Option<&str>, thumb: Option<&str>, cards: &[&Card], more: Option<&ShelfMore>) {
    let g = arrive::group(ui, id);
    let ((l, r), clicked) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, strap, thumb, Some(shelf_arrows(ui, id, false)), more.map(|m| m.label.as_str()))
    });
    if clicked && let Some(m) = more {
        if matches!(m.action, ShelfAction::PlaySongs) {
            let song_refs: Vec<&Track> = cards
                .iter()
                .filter_map(|c| match &c.target {
                    Target::Song(t) => Some(t),
                    _ => None,
                })
                .collect();
            trigger_shelf_more(Some(m), (!song_refs.is_empty()).then_some(song_refs.as_slice()), acts);
        } else {
            trigger_shelf_more(Some(m), None, acts);
        }
    }
    let nudge = r as i32 - l as i32;
    h_scroll_cards(ui, id, nudge, cards, CARD, theme::SPACE_CARD, |ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_CARD;
        for (i, c) in cards.iter().enumerate() {
            let is_liked = matches!(&c.target, Target::Song(t) if liked.contains(&t.id));
            arrive::item(ui, g, 1 + i, 16.0, |ui| card(ui, c, CARD, is_liked, None, acts));
        }
    });
}

/// The speed dial ("Listen again" / "Nghe lại") shelf: a single horizontal scrollable row
/// (supporting mixed square and 16:9 wide cards without row gaps) whose contextual More /
/// History button opens the shelf's endpoint or falls back to Library → History.
#[allow(clippy::too_many_arguments)]
fn speed_dial_shelf(ui: &mut Ui, liked: &HashSet<String>, acts: &mut Vec<Action>, id: &str, title: &str, strap: Option<&str>, thumb: Option<&str>, cards: &[&Card], more: Option<&ShelfMore>) {
    let g = arrive::group(ui, id);
    let label = more.map(|m| m.label.as_str()).unwrap_or_else(|| crate::tr!("nav-history"));
    let ((l, r), history) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, strap, thumb, Some(shelf_arrows(ui, id, false)), Some(label))
    });
    if history {
        if let Some(m) = more {
            trigger_shelf_more(Some(m), None, acts);
        } else {
            acts.push(Action::Go(Page::Library(LibTab::History)));
        }
    }
    let nudge = r as i32 - l as i32;
    h_scroll_cards(ui, id, nudge, cards, CARD, theme::SPACE_CARD, |ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_CARD;
        for (i, c) in cards.iter().enumerate() {
            let is_liked = matches!(&c.target, Target::Song(t) if liked.contains(&t.id));
            arrive::item(ui, g, 1 + i, 16.0, |ui| card(ui, c, CARD, is_liked, None, acts));
        }
    });
}

// ------------------------------------------------------------------ explore

fn explore(app: &mut App, ui: &mut Ui, now: f64) {
    page_title(ui, crate::tr!("nav-explore"));
    if app.explore.is_none() {
        placeholder(app, ui, now, 2, CARD);
        return;
    }
    let rows = Rows::new(app, now);
    let charts_loading = app.charts_loading;
    let mut picked_country: Option<String> = None;
    {
        let Some(e) = &app.explore else { return };

        // Charts section header with right-aligned Liquid Glass region selector pill on the same row.
        if !e.top.is_empty() || !e.top_artists.is_empty() || !e.charts.is_empty() || !e.chart_countries.is_empty() {
            ui.add_space(theme::SPACE_BLOCK);
            let look = &crate::preset::active().app;
            let title_px = (look.heading_px * 0.84).clamp(18.0, 20.0);
            ui.horizontal(|ui| {
                ui.set_min_height(38.0);
                ui.label(
                    RichText::new(crate::tr!("nav-charts").to_uppercase())
                        .font(theme::display(title_px))
                        .extra_letter_spacing(0.045 * title_px)
                        .line_height(Some(title_px * 1.42))
                        .color(theme::text()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    picked_country = chart_country_pill(ui, &e.chart_country, &e.chart_countries, charts_loading);
                });
            });
            ui.add_space(6.0);

            if !e.top.is_empty() {
                song_grid(ui, &rows, &app.liked, &mut app.actions, "ex-top", crate::tr!("nav-top-songs"), None, &e.top, 4, false, None);
            }
            if !e.top_artists.is_empty() {
                chart_artist_grid(ui, &mut app.actions, "ex-top-artists", "Nghệ sĩ hàng đầu", &e.top_artists, 4);
            }
            if !e.charts.is_empty() {
                card_row(ui, "ex-charts", "Bảng xếp hạng video", &e.charts, &mut app.actions);
            }
        }

        if !e.new_albums.is_empty() {
            card_row(ui, "ex-new", "Đĩa nhạc đơn và nhạc mới", &e.new_albums, &mut app.actions);
        }
        if !e.new_videos.is_empty() {
            card_row(ui, "ex-new-videos", "Video nhạc mới", &e.new_videos, &mut app.actions);
        }

        for (gi, g) in e.moods.iter().enumerate() {
            mood_grid(ui, g, gi, &mut app.actions);
        }
    }
    if let Some(code) = picked_country {
        app.chart_country = Some(code.clone());
        app.charts_loading = true;
        app.backend.request(crate::backend::Req::Charts(code));
    }
}

/// Translucent Liquid Glass pill dropdown matching `widgets::pill` ("Sắp xếp") style for
/// selecting the YouTube Music Charts region (Global / VN / US / …).
fn chart_country_pill(ui: &mut Ui, selected_code: &str, countries: &[crate::ytm::ChartCountry], loading: bool) -> Option<String> {
    let active_name = countries
        .iter()
        .find(|c| c.code.eq_ignore_ascii_case(selected_code))
        .map(|c| c.name.as_str())
        .unwrap_or_else(|| if selected_code.eq_ignore_ascii_case("ZZ") { "Toàn cầu" } else { selected_code });
    let label = if loading {
        format!("{active_name} • Đang tải...")
    } else {
        active_name.to_owned()
    };

    let font = theme::semibold(14.0);
    let text = widgets::galley(ui, &label, font, Color32::PLACEHOLDER, f32::INFINITY);
    let pad_x = 18.0;
    let chev_gap = 8.0;
    let chev_w = 15.0;
    let width = (text.size().x + pad_x * 2.0 + chev_gap + chev_w).max(116.0);
    let height = 38.0;
    let radius = 19.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = widgets::named(resp, "Chọn khu vực bảng xếp hạng").on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let active = if open { 1.0 } else { h };
    let c = &crate::preset::active().app.controls;
    let r = rect.shrink(if resp.is_pointer_button_down_on() { (1.0 - c.press_scale) * 10.0 } else { 0.0 });
    let fill = theme::glass(c.button_fill + c.button_hover * active);
    let fg = theme::text();
    ui.painter().rect_filled(r, radius, fill);
    if c.press_fill > 0.0 && resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(r, radius, theme::glass(c.press_fill));
    }
    let edge = c.ghost_outline + c.hover_border * active;
    if edge > 0.0 {
        ui.painter().rect_stroke(r, radius, egui::Stroke::new(1.0, theme::glass(edge)), egui::StrokeKind::Inside);
    }
    widgets::focus_ring(ui, &resp, r, radius);

    let text_pos = pos2(r.left() + pad_x, r.center().y - text.size().y * 0.5);
    ui.painter().galley(text_pos, text, fg);
    widgets::icon_at(ui, pos2(r.right() - pad_x - chev_w * 0.5 + 1.0, r.center().y), icon::CHEVRON_DOWN, 15.0, fg);

    let mut chosen = None;
    widgets::menu_popup(&resp).show(|ui| {
        widgets::menu_body(ui, 230.0);
        dropdown_list(ui, 340.0, |ui| {
            for country in countries {
                let is_sel = country.code.eq_ignore_ascii_case(selected_code);
                let row = option_row(ui, &country.name, is_sel);
                if is_sel && resp.clicked() {
                    row.scroll_to_me(Some(egui::Align::Center));
                }
                if row.clicked() {
                    if !is_sel {
                        chosen = Some(country.code.clone());
                    }
                    ui.close();
                }
            }
        });
    });
    chosen
}

/// Translate standard browse labels while keeping YouTube's titles and filter params intact.
pub(super) fn browse_label(title: &str) -> &str {
    match title {
        "Moods & genres" => tr!("nav-mood-genres"),
        "Podcasts" => tr!("nav-podcasts"),
        "Moods & moments" => tr!("mood-group-moments"),
        "Genres" => tr!("mood-group-genres"),
        "Autumn" => tr!("mood-autumn"),
        "Chill" => tr!("mood-chill"),
        "Commute" => tr!("mood-commute"),
        "Energize" => tr!("mood-energize"),
        "Feel good" => tr!("mood-feel-good"),
        "Focus" => tr!("mood-focus"),
        "Gaming" => tr!("mood-gaming"),
        "Party" => tr!("mood-party"),
        "Relax" => tr!("mood-relax"),
        "Romance" => tr!("mood-romance"),
        "Sad" => tr!("mood-sad"),
        "Sleep" => tr!("mood-sleep"),
        "Summer" => tr!("mood-summer"),
        "Winter" => tr!("mood-winter"),
        "Workout" => tr!("mood-workout"),
        "African" => tr!("genre-african"),
        "Arabic" => tr!("genre-arabic"),
        "Blues" => tr!("genre-blues"),
        "Bollywood & Indian" => tr!("genre-bollywood"),
        "Classical" => tr!("genre-classical"),
        "Country & Americana" => tr!("genre-country"),
        "Dance & electronic" => tr!("genre-dance"),
        "Decades" => tr!("genre-decades"),
        "Family" => tr!("genre-family"),
        "Folk & acoustic" => tr!("genre-folk"),
        "German hip-hop" => tr!("genre-german-hip-hop"),
        "German pop" => tr!("genre-german-pop"),
        "Hip-hop" => tr!("genre-hip-hop"),
        "Indie & alternative" => tr!("genre-indie"),
        "J-Pop" => tr!("genre-j-pop"),
        "Jazz" => tr!("genre-jazz"),
        "K-Pop" => tr!("genre-k-pop"),
        "Latin" => tr!("genre-latin"),
        "Mandopop & cantopop" => tr!("genre-mandopop"),
        "Metal" => tr!("genre-metal"),
        "Pop" => tr!("genre-pop"),
        "R&B & soul" => tr!("genre-rnb"),
        "Reggae & caribbean" => tr!("genre-reggae"),
        "Rock" => tr!("genre-rock"),
        "Schlager" => tr!("genre-schlager"),
        "Soundtracks & musicals" => tr!("genre-soundtracks"),
        "Throwback" => tr!("home-throwback"),
        "Song mixes" => tr!("home-song-mixes"),
        _ => title,
    }
}

/// A group of Moods & genres:
/// - "Dành cho bạn" ("For you") → 6 Figma Dark Glass / Fluted / Inferno / Violet Eclipse 4:3 cards (`4166:23399`)
/// - "Tâm trạng và khoảnh khắc" → 11 Figma Soft Glow Pastel 4:3 cards (`4155:3098`)
/// - "Dòng nhạc" → 26 Figma Dark Neon / Aurora / Eclipse / Glass 4:3 cards (`4166:22858`)
fn mood_grid(ui: &mut Ui, g: &crate::ytm::MoodGroup, group_idx: usize, acts: &mut Vec<Action>) {
    let arr = arrive::group(ui, ("moods", &g.title));
    arrive::item(ui, arr, 0, 10.0, |ui| shelf_header(ui, browse_label(&g.title), None, None, None));
    let style = super::explore_cards::group_style(&g.title, group_idx);
    let gap = theme::SPACE_CARD;
    let w = ui.available_width();
    let cols = ((w + gap) / (190.0 + gap)).floor().clamp(2.0, 6.0);
    // A little under the exact share, so rounding never pushes the last one to a new line.
    let bw = ((w - gap * (cols - 1.0)) / cols - 0.5).max(120.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for (i, m) in g.moods.iter().enumerate() {
            let title = browse_label(&m.title);
            let [_, r, gr, b] = m.color.to_be_bytes();
            let resp = arrive::item(ui, arr, 1 + i / 2, 10.0, |ui| {
                super::explore_cards::paint_category_card(ui, title, [r, gr, b], style, i, bw)
            });
            if resp.clicked() {
                acts.push(Action::Go(Page::Mood(m.params.clone())));
            }
        }
    });
    ui.add_space(theme::SPACE_SM);
}

/// A Moods & genres category: its shelves of playlists.
fn mood(app: &mut App, ui: &mut Ui, params: &str, now: f64) {
    let Some(m) = app.mood.as_ref().filter(|m| m.params == params) else {
        placeholder(app, ui, now, 3, CARD);
        return;
    };
    page_title(ui, browse_label(&m.title));
    let rows = Rows::new(app, now);
    for (i, s) in m.shelves.iter().enumerate() {
        let id = format!("{:?}", ("mood", i, &s.title, params));
        match &s.kind {
            ShelfKind::Cards(cards) => {
                let cards: Vec<&Card> = cards.iter().filter(|c| !matches!(&c.target, Target::Song(t) if !rows.shows(t))).collect();
                if !cards.is_empty() {
                    cards_shelf(ui, &app.liked, &mut app.actions, &id, &s.title, s.strapline.as_deref(), s.strap_thumb.as_deref(), &cards, s.more.as_ref());
                }
            }
            ShelfKind::Songs { tracks, rows: n } => {
                song_grid(ui, &rows, &app.liked, &mut app.actions, &id, &s.title, s.strapline.as_deref(), tracks, *n, false, s.more.as_ref());
            }
        }
    }
}

pub(super) fn page_title(ui: &mut Ui, title: &str) {
    ui.add_space(theme::SPACE_CARD);
    ui.label(RichText::new(title.to_uppercase()).font(theme::type_page_title()).extra_letter_spacing(0.7).color(theme::text()));
}

// ------------------------------------------------------------------ search

fn search(app: &mut App, ui: &mut Ui, q: &str, now: f64) {
    let pick = super::transfer::pick_banner(app, ui);
    if let Some(section) = app.search_all_shown() {
        search_all(app, ui, q, section, pick, now);
        return;
    }
    scope_tabs(app, ui, q);
    let scope = app.scope_for(q);
    if shown_results(&app.search, &app.scoped, q, scope).is_none() {
        placeholder(app, ui, now, 2, CARD);
        return;
    }
    if scope == Scope::Video {
        search_video_tab(app, ui, q, pick, now);
        return;
    }
    let rows = Rows::new(app, now);
    // A song played from here starts its radio, as in YouTube Music, rather than the other
    // results queued after it; the one playing pauses or resumes.
    let current = app.playing_song();
    let play = |t: &Track| search_play(t, pick, &current);
    let Some(r) = shown_results(&app.search, &app.scoped, q, scope) else { return };
    // Songs and Videos open in full from their Show all.
    let mut show_all: Option<SearchSection> = None;
    let acts = &mut app.actions;
    let liked = &app.liked;
    // Songs here can be dragged onto a playlist in the sidebar, but not into another order.
    let drag = &mut app.row_drag;
    let ids = |section: &str| egui::Id::unique(("search", section));
    // Each search's shelves scroll on their own: one scrolled for an earlier query
    // doesn't open scrolled here.
    let shelf = |name: &str| format!("s-{name}-{scope:?}-{q}");
    let tracks: Vec<&Track> = r.tracks.iter().filter(|t| rows.shows(t)).collect();
    let videos: Vec<&Track> = r.videos.iter().filter(|t| rows.shows(t)).collect();
    let karaoke: Vec<&Track> = r.karaoke.iter().filter(|t| rows.shows(t)).collect();
    let episodes: Vec<&Track> = r.episodes.iter().filter(|t| rows.shows(t)).collect();
    // A list whose rows are all hidden (explicit ones, say) can still have more to show.
    let more = r.tracks_more.is_some() || r.videos_more.is_some();
    if !more && tracks.is_empty() && videos.is_empty() && karaoke.is_empty() && r.artists.is_empty() && r.albums.is_empty() && r.playlists.is_empty() && r.community.is_empty() && r.podcasts.is_empty() && episodes.is_empty() {
        page_title(
            ui,
            match scope {
                Scope::Everywhere | Scope::Video => crate::tr!("nav-no-results"),
                Scope::Library => crate::tr!("nav-no-library-results"),
                Scope::Uploads => crate::tr!("nav-no-upload-results"),
            },
        );
        return;
    }
    ui.add_space(8.0);
    if let Some(badge) = r.mood_badge.as_deref() {
        ui.horizontal(|ui| {
            let g = widgets::galley(ui, badge, theme::semibold(12.5), Color32::WHITE, 420.0);
            let (pill_r, _) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 28.0), Sense::hover());
            let accent = theme::legible_accent(theme::current_accent(ui.ctx()));
            ui.painter().rect_filled(pill_r, 14.0, theme::with_alpha(accent, 0.22));
            ui.painter().rect_stroke(pill_r, 14.0, egui::Stroke::new(1.0, theme::with_alpha(accent, 0.45)), egui::StrokeKind::Inside);
            ui.painter().galley(pill_r.center() - g.size() * 0.5, g, theme::text());
        });
        ui.add_space(12.0);
    }
    // Prioritized lyrics-snippet match section shown ABOVE standard title/artist results.
    let lyric_hits: Vec<(&Track, &str)> = r
        .lyric_matches
        .iter()
        .filter(|(t, _)| rows.shows(t))
        .map(|(t, s)| (t, s.as_str()))
        .collect();
    if !lyric_hits.is_empty() {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                widgets::icon_at(ui, ui.cursor().min + vec2(9.0, 12.0), icon::MIC_VOCAL, 16.0, theme::legible_accent(theme::current_accent(ui.ctx())));
                ui.add_space(20.0);
                ui.label(
                    RichText::new("KHỚP LỜI BÀI HÁT")
                        .font(theme::display(18.0))
                        .extra_letter_spacing(0.5),
                );
            });
            ui.add_space(8.0);
            for (i, (t, snippet)) in lyric_hits.iter().enumerate() {
                ui.push_id(("lyric-hit", i), |ui| {
                    let o = RowOpts { pick, plays_col: false, ..rows.opts(liked, t, None, false) };
                    if track_row(ui, t, &o, acts).clicked() {
                        acts.push(play(t));
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(56.0);
                        ui.label(
                            RichText::new(format!("“{snippet}”"))
                                .font(theme::regular(12.0))
                                .color(theme::text_dim()),
                        );
                    });
                    ui.add_space(4.0);
                });
            }
        });
        ui.add_space(20.0);
    }
    // Top result: the first artist when the query names one (accent-insensitive), otherwise the highest-relevance song.
    let top_card = |ui: &mut Ui, acts: &mut Vec<Action>| {
        let q_fold = crate::recommend::fold_vi_ascii(q);
        if !q_fold.is_empty()
            && let Some(top) = r.artists.first().filter(|a| crate::recommend::fold_vi_ascii(&a.title) == q_fold)
        {
            top_result(ui, top, false, false, acts);
        } else if let Some(t) = tracks.first().copied().or_else(|| videos.first().copied()) {
            let kind_label = if t.has_video() && tracks.is_empty() { "Video YouTube" } else { tr!("ui-song") };
            let c = Card {
                title: t.title.clone(),
                subtitle: format!("{kind_label} • {}", t.artist_line()),
                thumbs: t.thumbs.clone(),
                target: Target::Song(t.clone()),
                round: false,
                links: t.artists.clone(),
                album: None,
                wide: false,
            };
            top_result(ui, &c, liked.contains(&t.id), pick, acts);
        }
    };
    let mut songs = |ui: &mut Ui, acts: &mut Vec<Action>| {
        ui.vertical(|ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(
                        RichText::new(crate::tr!("nav-songs").to_uppercase())
                            .font(theme::display(20.0))
                            .extra_letter_spacing(0.5),
                    );
                    // A song played alone starts its radio; this plays the songs found, in order
                    // (these and More songs), as a list does.
                    if !pick && !tracks.is_empty() && widgets::compact_pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                        acts.push(Action::PlayFound(tracks.iter().map(|&t| t.clone()).collect(), 0));
                    }
                    if tracks.len() > 4 || r.tracks_more.is_some() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::compact_pill(ui, crate::tr!("nav-see-more"), None, false).clicked() {
                                show_all = Some(SearchSection::Songs);
                            }
                        });
                    }
                },
            );
            ui.add_space(10.0);
            let plays_col = tracks.iter().take(4).any(|t| t.plays.is_some());
            let g = arrive::group(ui, "search-songs");
            for (i, t) in tracks.iter().copied().take(4).enumerate() {
                // Its own scope, so a picked-up row dims alone.
                ui.push_id(i, |ui| {
                    row_drag::grip(ui, drag, ids("songs"), i, t);
                    let o = RowOpts { pick, plays_col, ..rows.opts(liked, t, None, false) };
                    if arrive::item(ui, g, i, 10.0, |ui| track_row(ui, t, &o, acts)).clicked() {
                        acts.push(play(t));
                    }
                });
            }
            row_drag::carry(ui, drag, ids("songs"));
        });
    };
    // Songs beside it while there's room for their rows, else under it.
    if ui.available_width() >= TOP_RESULT_W + TOP_RESULT_GAP + SONGS_MIN_W {
        ui.horizontal_top(|ui| {
            top_card(ui, acts);
            ui.add_space(TOP_RESULT_GAP);
            songs(ui, acts);
        });
    } else {
        top_card(ui, acts);
        if !tracks.is_empty() || r.tracks_more.is_some() {
            ui.add_space(26.0);
            songs(ui, acts);
        }
    }
    card_row(ui, &shelf("artists"), crate::tr!("nav-artists"), &r.artists, acts);
    card_row(ui, &shelf("albums"), crate::tr!("nav-albums"), &r.albums, acts);
    if (!videos.is_empty() || r.videos_more.is_some()) && !app.hide_search_videos {
        let video_cards: Vec<Card> = videos.iter().copied().take(VIDEOS_SHOWN).map(search_video_card).collect();
        if search_wide_video_shelf(
            ui,
            liked,
            acts,
            &shelf("videos-wide"),
            "Video YouTube",
            Some("YOUTUBE"),
            &video_cards,
            pick,
            videos.len() > VIDEOS_SHOWN || r.videos_more.is_some(),
        ) {
            show_all = Some(SearchSection::Videos);
        }
    }
    if !karaoke.is_empty() && !app.hide_search_videos {
        let kara_cards: Vec<Card> = karaoke.iter().copied().take(VIDEOS_SHOWN).map(search_video_card).collect();
        if search_wide_video_shelf(
            ui,
            liked,
            acts,
            &shelf("karaoke-wide"),
            crate::tr!("nav-karaoke-youtube"),
            Some("KARAOKE"),
            &kara_cards,
            pick,
            karaoke.len() > VIDEOS_SHOWN,
        ) {
            show_all = Some(SearchSection::Karaoke);
        }
    }
    if tracks.len() > 4 {
        ui.add_space(26.0);
        if search_heading(ui, crate::tr!("nav-more-songs"), r.tracks_more.is_some()) {
            show_all = Some(SearchSection::Songs);
        }
        ui.add_space(10.0);
        let plays_col = tracks.iter().skip(4).any(|t| t.plays.is_some());
        let g = arrive::group(ui, "search-more");
        for (i, t) in tracks.iter().copied().skip(4).enumerate() {
            ui.push_id(("more", i), |ui| {
                row_drag::grip(ui, drag, ids("more"), i, t);
                let o = RowOpts { pick, plays_col, ..rows.opts(liked, t, None, true) };
                if arrive::item(ui, g, i, 10.0, |ui| track_row(ui, t, &o, acts)).clicked() {
                    acts.push(play(t));
                }
            });
        }
        row_drag::carry(ui, drag, ids("more"));
    }
    card_row(ui, &shelf("pl"), crate::tr!("nav-playlists"), &r.playlists, acts);
    card_row(ui, &shelf("community"), crate::tr!("nav-community-playlists"), &r.community, acts);
    card_row(ui, &shelf("podcasts"), crate::tr!("nav-podcasts"), &r.podcasts, acts);
    if !episodes.is_empty() {
        ui.add_space(26.0);
        ui.label(RichText::new(crate::tr!("nav-episodes").to_uppercase()).font(theme::display(21.0)).extra_letter_spacing(0.5));
        ui.add_space(10.0);
        for (i, t) in episodes.iter().copied().take(6).enumerate() {
            ui.push_id(("episodes", i), |ui| {
                row_drag::grip(ui, drag, ids("episodes"), i, t);
                let o = RowOpts { pick, ..rows.opts(liked, t, None, false) };
                if track_row(ui, t, &o, acts).clicked() {
                    // An episode plays alone: a radio from it would queue songs after it.
                    acts.push(match play(t) {
                        Action::Open(Target::Song(t)) => Action::Play(vec![t], 0),
                        other => other,
                    });
                }
            });
        }
        row_drag::carry(ui, drag, ids("episodes"));
    }
    if show_all.is_some() {
        app.show_search_all(show_all);
    }
}

/// The videos the search page shows: Show all has the rest.
const VIDEOS_SHOWN: usize = 10;

/// What clicking a found song does: picking a transfer match picks it, the one playing
/// pauses or resumes, any other starts its radio.
fn search_play(t: &Track, pick: bool, current: &widgets::PlayingSong) -> Action {
    if pick {
        Action::TransferPick(t.clone())
    } else if current.is(&t.id) {
        Action::TogglePlay
    } else {
        Action::Open(Target::Song(t.clone()))
    }
}

fn show_all_pill(ui: &mut Ui) -> bool {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| widgets::compact_pill(ui, crate::tr!("nav-show-all"), None, false).clicked()).inner
}

/// Large 16:9 horizontal video card shelf matching the "Âm nhạc YouTube" visual style,
/// with `< >` scroll arrows and an optional right-aligned "Xem thêm" pill.
#[allow(clippy::too_many_arguments)]
fn search_wide_video_shelf(
    ui: &mut Ui,
    liked: &HashSet<String>,
    acts: &mut Vec<Action>,
    id: &str,
    title: &str,
    strap: Option<&str>,
    cards: &[Card],
    pick: bool,
    has_more: bool,
) -> bool {
    if cards.is_empty() {
        return false;
    }
    let g = arrive::group(ui, id);
    let action_label = has_more.then(|| crate::tr!("nav-see-more"));
    let ((l, r), more_clicked) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, strap, None, Some(shelf_arrows(ui, id, false)), action_label)
    });
    let nudge = r as i32 - l as i32;
    let card_refs: Vec<&Card> = cards.iter().collect();
    let start_actions = acts.len();
    h_scroll_cards(ui, id, nudge, &card_refs, CARD, theme::SPACE_CARD, |ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_CARD;
        for (i, c) in cards.iter().enumerate() {
            let is_liked = matches!(&c.target, Target::Song(t) if liked.contains(&t.id));
            arrive::item(ui, g, 1 + i, 16.0, |ui| card(ui, c, CARD, is_liked, None, acts));
        }
    });
    if pick {
        for a in &mut acts[start_actions..] {
            if let Action::Open(Target::Song(t)) = a {
                *a = Action::TransferPick(t.clone());
            }
        }
    }
    more_clicked
}

/// A search section's heading, with Show all at its end when there's more than it shows.
fn search_heading(ui: &mut Ui, title: &str, show_all: bool) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title.to_uppercase()).font(theme::type_section_title()).extra_letter_spacing(0.5));
        show_all && show_all_pill(ui)
    })
    .inner
}

/// A search's Show all: every song or video found, the next page loading as the end of
/// the list comes near, until YouTube Music has no more.
fn search_all(app: &mut App, ui: &mut Ui, q: &str, section: SearchSection, pick: bool, now: f64) {
    let scope = app.scope_for(q);
    if shown_results(&app.search, &app.scoped, q, scope).is_none() {
        placeholder(app, ui, now, 2, CARD);
        return;
    }
    let rows = Rows::new(app, now);
    let current = app.playing_song();
    let Some(r) = shown_results(&app.search, &app.scoped, q, scope) else { return };
    let (title, found, more, loading) = match section {
        SearchSection::Songs => (crate::tr!("nav-songs"), &r.tracks, r.tracks_more.is_some(), r.tracks_more_loading),
        SearchSection::Videos => (crate::tr!("nav-videos"), &r.videos, r.videos_more.is_some(), r.videos_more_loading),
        SearchSection::Karaoke => (crate::tr!("nav-karaoke-youtube"), &r.karaoke, false, false),
    };
    let found: Vec<&Track> = found.iter().filter(|t| rows.shows(t)).collect();
    let acts = &mut app.actions;
    let liked = &app.liked;
    let drag = &mut app.row_drag;
    let mut close = false;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.spacing_mut().item_spacing.x = 10.0;
        if widgets::icon_button(ui, icon::CHEVRON_LEFT, 20.0, crate::tr!("nav-back"), false).clicked() {
            close = true;
        }
        ui.label(RichText::new(title.to_uppercase()).font(theme::display(20.0)).extra_letter_spacing(0.5));
        if !pick && section == SearchSection::Songs && !found.is_empty() && widgets::compact_pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
            acts.push(Action::PlayFound(found.iter().map(|&t| t.clone()).collect(), 0));
        }
    });
    ui.add_space(12.0);
    if matches!(section, SearchSection::Videos | SearchSection::Karaoke) {
        let video_cards: Vec<Card> = found.iter().copied().map(search_video_card).collect();
        let start_actions = acts.len();
        wide_card_grid(ui, liked, acts, &format!("search-all-wide-{section:?}-{q}"), &video_cards);
        if pick {
            for a in &mut acts[start_actions..] {
                if let Action::Open(Target::Song(t)) = a {
                    *a = Action::TransferPick(t.clone());
                }
            }
        }
    } else {
        let list = egui::Id::unique(("search-all", section));
        let plays_col = found.iter().any(|t| t.plays.is_some());
        let g = arrive::group(ui, ("search-all", section));
        for (i, t) in found.iter().copied().enumerate() {
            ui.push_id(i, |ui| {
                row_drag::grip(ui, drag, list, i, t);
                let o = RowOpts { pick, plays_col, ..rows.opts(liked, t, None, section == SearchSection::Songs) };
                if arrive::item(ui, g, i, 10.0, |ui| track_row(ui, t, &o, acts)).clicked() {
                    acts.push(search_play(t, pick, &current));
                }
            });
        }
        row_drag::carry(ui, drag, list);
    }
    // While there's another page, rows still to come end the list; the next page is
    // asked for once they're less than a screen away, one page at a time.
    let mut load = false;
    if more {
        let top = ui.cursor().top();
        widgets::skeleton_rows(ui, now, 2);
        let near = Rect::from_x_y_ranges(ui.max_rect().x_range(), top - 600.0..=ui.cursor().top());
        load = !loading && ui.is_rect_visible(near);
    }
    if close {
        app.show_search_all(None);
    } else if load {
        search_more(app, q, scope, section);
    }
}

/// Ask for the next page of a search's songs or videos, while there is one and none is
/// on its way.
fn search_more(app: &mut App, q: &str, scope: Scope, section: SearchSection) {
    // YouTube Web and YouTube Music results come in pages.
    if !matches!(scope, Scope::Everywhere | Scope::Video) {
        return;
    }
    let Some(r) = app.search.as_mut().filter(|r| r.query == q) else { return };
    let (more, loading) = match section {
        SearchSection::Songs => (&r.tracks_more, &mut r.tracks_more_loading),
        SearchSection::Videos => (&r.videos_more, &mut r.videos_more_loading),
        SearchSection::Karaoke => return,
    };
    if let Some(token) = more.clone().filter(|_| !*loading) {
        *loading = true;
        app.backend.request(crate::backend::Req::SearchMore { query: q.to_owned(), scope, section, token });
    }
}

#[cfg(test)]
const SEARCH_SCOPES: &[Scope] = &[Scope::Everywhere, Scope::Video];

/// Centered Liquid Glass Music / Video segmented capsule over search results (Figma 4129:3097).
fn scope_tabs(app: &mut App, ui: &mut Ui, q: &str) {
    let shown = app.scope_for(q);
    let is_video = shown == Scope::Video;
    let active_font = theme::bold(14.0);
    let idle_font = theme::semibold(14.0);
    let yt_label = "Music";
    let video_label = crate::tr!("nav-videos");
    let yt_w = ui.painter().layout_no_wrap(yt_label.to_owned(), active_font.clone(), Color32::WHITE).size().x;
    let video_w = ui.painter().layout_no_wrap(video_label.to_owned(), active_font.clone(), Color32::WHITE).size().x;

    ui.add_space(6.0);
    let row_w = ui.available_width().max(yt_w + video_w + 80.0);
    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 40.0), Sense::hover());
    let capsule = super::nowplaying::SwitchCapsule::new(row_rect.center(), [yt_w, video_w]);

    let yt_resp = named(ui.interact(capsule.segments[0], ui.scope_id().with(("search-tab", "yt")), Sense::click()), yt_label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let video_resp = named(ui.interact(capsule.segments[1], ui.scope_id().with(("search-tab", "video")), Sense::click()), video_label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let glass_look = app.look().app.glass.switch.unwrap_or([10.0, 1.15, 0.96]);
    super::nowplaying::paint_liquid_glass_capsule_shadow(ui.painter(), capsule.outer.translate(vec2(0.0, 4.0)), capsule.outer_radius, 22.0, 0.08);
    crate::shader::frost(ui.painter(), capsule.outer, crate::shader::Frost { look: glass_look, radius: capsule.outer_radius, opacity: 1.0, fade: 0.0 });
    super::nowplaying::paint_liquid_glass_capsule(ui.painter(), capsule.outer, capsule.outer_radius, false, 0.06);

    let (active_fill, active_rim, active_fg) = theme::active_tab_colors(ui.ctx());
    let slide = theme::anim_spring_tier(ui.ctx(), "search-scope-pill-slide", if is_video { 1.0 } else { 0.0 }, theme::SpringTier::Tap);
    let thumb = capsule.thumb(slide);
    let active_hovered = if is_video { video_resp.hovered() } else { yt_resp.hovered() };
    let thumb_fill = if active_hovered { theme::lerp_color(active_fill, Color32::WHITE, 0.06) } else { active_fill };
    ui.painter().rect_filled(thumb, capsule.inner_radius, thumb_fill);
    ui.painter().rect_stroke(thumb, capsule.inner_radius, egui::Stroke::new(1.0, active_rim), egui::StrokeKind::Inside);

    let slide_clamped = slide.clamp(0.0, 1.0);
    for (i, (label, resp, active_t)) in [
        (yt_label, &yt_resp, 1.0 - slide_clamped),
        (video_label, &video_resp, slide_clamped),
    ]
    .into_iter()
    .enumerate()
    {
        let idle = if theme::light() { 0.66 } else { 0.84 };
        let hover_a = if theme::light() { 0.90 } else { 0.96 };
        let off_col = if theme::light() {
            theme::with_alpha(Color32::from_rgb(18, 18, 22), if resp.hovered() { hover_a } else { idle })
        } else {
            theme::with_alpha(Color32::WHITE, if resp.hovered() { hover_a } else { idle })
        };
        let text_col = theme::lerp_color(off_col, active_fg, active_t);
        let font = if active_t >= 0.5 { active_font.clone() } else { idle_font.clone() };
        ui.painter().text(capsule.segments[i].center(), egui::Align2::CENTER_CENTER, label, font, text_col);
        widgets::focus_ring(ui, resp, capsule.segments[i], capsule.inner_radius);
    }

    let picked = if yt_resp.clicked() {
        Some(Scope::Everywhere)
    } else if video_resp.clicked() {
        Some(Scope::Video)
    } else {
        None
    };
    ui.add_space(6.0);
    match picked {
        Some(scope) if scope == shown => app.refresh(),
        Some(scope) => {
            app.search_scope = (q.to_owned(), scope);
            app.page_loaded();
        }
        None => {}
    }
}

/// The results of the search tab shown, once they're in.
fn shown_results<'a>(search: &'a Option<SearchResults>, scoped: &'a [SearchResults], q: &str, scope: Scope) -> Option<&'a SearchResults> {
    match scope {
        Scope::Everywhere | Scope::Video => search.as_ref().filter(|r| r.query == q),
        _ => scoped.iter().find(|r| r.query == q && r.scope == scope),
    }
}

fn search_video_card(t: &Track) -> Card {
    let mut parts = Vec::new();
    let artist = t.artist_line();
    if !artist.is_empty() {
        parts.push(artist);
    }
    if let Some(d) = t.duration {
        parts.push(super::fmt_time(d));
    }
    if let Some(p) = t.plays {
        parts.push(crate::tr!("status-plays", count = p, shown = crate::i18n::decimal(&compact(p))));
    }
    if parts.is_empty() {
        parts.push(crate::tr!("nav-videos").to_owned());
    }
    Card {
        title: t.title.clone(),
        subtitle: parts.join(" • "),
        thumbs: t.thumbs.clone(),
        target: Target::Song(Track { music_video: false, video: true, ..t.clone() }),
        round: false,
        links: t.artists.clone(),
        album: None,
        wide: true,
    }
}

fn wide_card_grid(ui: &mut Ui, liked: &HashSet<String>, acts: &mut Vec<Action>, id_prefix: &str, cards: &[Card]) {
    let gap = 18.0;
    let avail = ui.available_width().max(260.0);
    let base_w = (CARD * 16.0 / 9.0).round();
    let cols = ((avail + gap) / (base_w + gap)).round().max(1.0) as usize;
    let col_w = ((avail - gap * cols.saturating_sub(1) as f32) / cols as f32).max(220.0);
    let card_h = (col_w * 9.0 / 16.0).round();
    let g = arrive::group(ui, id_prefix);
    for (row_idx, row_cards) in cards.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (col_idx, c) in row_cards.iter().enumerate() {
                let is_liked = matches!(&c.target, Target::Song(t) if liked.contains(&t.id));
                let idx = row_idx * cols + col_idx;
                ui.push_id((id_prefix, row_idx, col_idx), |ui| {
                    arrive::item(ui, g, idx, 14.0, |ui| card(ui, c, card_h, is_liked, None, acts));
                });
            }
        });
        ui.add_space(18.0);
    }
}

fn search_video_tab(app: &mut App, ui: &mut Ui, q: &str, pick: bool, now: f64) {
    let rows = Rows::new(app, now);
    let Some(r) = shown_results(&app.search, &app.scoped, q, Scope::Video) else { return };
    let videos: Vec<&Track> = r.videos.iter().filter(|t| rows.shows(t)).collect();
    let karaoke: Vec<&Track> = r.karaoke.iter().filter(|t| rows.shows(t)).collect();
    let more = r.videos_more.is_some();
    let loading = r.videos_more_loading;

    if !more && videos.is_empty() && karaoke.is_empty() {
        page_title(ui, crate::tr!("nav-no-results"));
        return;
    }

    let acts = &mut app.actions;
    let liked = &app.liked;
    let start_actions = acts.len();

    if crate::sources::is_karaoke_query(q) {
        let mut merged: Vec<Track> = karaoke.iter().map(|t| (*t).clone()).collect();
        for v in videos {
            if !merged.iter().any(|existing| crate::sources::is_same_track(existing, v)) {
                merged.push(v.clone());
            }
        }
        let cards: Vec<Card> = merged.iter().map(search_video_card).collect();
        if !cards.is_empty() {
            shelf_header(ui, crate::tr!("nav-karaoke-youtube"), Some("KARAOKE"), None, None);
            wide_card_grid(ui, liked, acts, &format!("sv-kara-{q}"), &cards);
        }
    } else {
        let video_cards: Vec<Card> = videos.iter().copied().map(search_video_card).collect();
        if !video_cards.is_empty() {
            shelf_header(ui, "Video YouTube", Some("YOUTUBE"), None, None);
            wide_card_grid(ui, liked, acts, &format!("sv-vid-{q}"), &video_cards);
        }
        let kara_cards: Vec<Card> = karaoke.iter().copied().map(search_video_card).collect();
        if !kara_cards.is_empty() {
            shelf_header(ui, crate::tr!("nav-karaoke-youtube"), Some("KARAOKE"), None, None);
            wide_card_grid(ui, liked, acts, &format!("sv-kara-{q}"), &kara_cards);
        }
    }

    if pick {
        for a in &mut acts[start_actions..] {
            if let Action::Open(Target::Song(t)) = a {
                *a = Action::TransferPick(t.clone());
            }
        }
    }

    if more {
        let top = ui.cursor().top();
        widgets::skeleton_rows(ui, now, 2);
        let near = Rect::from_x_y_ranges(ui.max_rect().x_range(), top - 600.0..=ui.cursor().top());
        if !loading && ui.is_rect_visible(near) {
            search_more(app, q, Scope::Everywhere, SearchSection::Videos);
        }
    }
}

/// The Top result card's width, and the gap after it when Songs are beside it.
const TOP_RESULT_W: f32 = 420.0;
const TOP_RESULT_GAP: f32 = 24.0;
/// The narrowest Songs column shown beside Top result: below it, Songs go under it.
const SONGS_MIN_W: f32 = 320.0;

/// `pick`: choosing a transfer match, so clicking a song picks it.
fn top_result(ui: &mut Ui, c: &Card, liked: bool, pick: bool, acts: &mut Vec<Action>) {
    ui.vertical(|ui| {
        let w = ui.available_width().clamp(260.0, TOP_RESULT_W);
        ui.allocate_ui_with_layout(
            vec2(w, 30.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(crate::tr!("nav-top-result").to_uppercase())
                        .font(theme::display(20.0))
                        .extra_letter_spacing(0.5),
                );
            },
        );
        ui.add_space(10.0);
        // Narrower in a window too narrow for it.
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 236.0), Sense::click());
        let resp = named(resp, &c.title).on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), widgets::pointer_on(&resp), 0.2);
        let pad = 20.0;
        let poster_r = if c.round { 55.0 } else { theme::card_radius() };
        // Perfect Corner rule: Outer Radius = Inner Radius + Padding.
        let outer_r = theme::concentric_radius(theme::card_radius(), pad).min(rect.height() * 0.5);
        ui.painter().rect_filled(rect, outer_r, theme::glass(0.07 + 0.05 * h));
        let img = Rect::from_min_size(rect.min + vec2(pad, pad), Vec2::splat(110.0));
        let poster_hovered = ui.rect_contains_pointer(img)
            && (!c.round || ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| (p - img.center()).length() <= 55.0));
        let top_pose = widgets::interactive_poster_state(ui, resp.id.with("top-3d"), img, poster_hovered);
        let top_bleed = widgets::hover_bleed_for(ui, img, &top_pose, Some([4.0, 18.0, 0.30]));
        {
            let mut pui = ui.new_child(egui::UiBuilder::new().max_rect(top_bleed));
            pui.set_clip_rect(top_bleed);
            widgets::paint_interactive_poster(&pui, img, &c.thumbs, poster_r, false, 1.0, &top_pose, true);
        }
        let x = rect.left() + pad;
        let top_title = widgets::rebrand_text(&c.title);
        widgets::text_at(ui, pos2(x, img.bottom() + 16.0), &top_title, theme::bold(26.0), theme::text(), rect.width() - pad * 2.0);
        widgets::linked_text(ui, pos2(x, img.bottom() + 52.0), &c.subtitle, &c.links, theme::regular(14.0), theme::text_dim(), rect.width() - pad * 2.0, acts);
        // Hover-only play button centered on the poster itself.
        let active = widgets::active_state(ui, &c.target);
        let playing = active == Some(true);
        let play_h = theme::anim_bool(ui.ctx(), resp.id.with("top-poster-play"), poster_hovered, 0.16);
        let mut play_hit = false;
        if play_h > 0.01 {
            let pc = img.center() + top_pose.parallax;
            let pr = Rect::from_center_size(pc, Vec2::splat(46.0));
            let label = if playing { tr!("player-pause-item", title = c.title.as_str()) } else { tr!("player-play-item", title = c.title.as_str()) };
            let p = named(ui.interact(pr, resp.id.with("play"), Sense::click()), &label).on_hover_cursor(egui::CursorIcon::PointingHand);
            let ph = theme::anim_bool(ui.ctx(), p.id.with("h"), p.hovered(), 0.12);
            widgets::paint_poster_play_button(ui, ui.painter(), pc, 22.0, ph, play_h, playing);
            play_hit = p.clicked();
        }
        let behavior = if matches!(c.target, Target::Song(_)) { egui::PopupCloseBehavior::CloseOnClickOutside } else { egui::PopupCloseBehavior::CloseOnClick };
        super::dissolve::record_card(
            ui.ctx(),
            resp.rect,
            outer_r,
            img,
            poster_r,
            &c.target,
            &c.thumbs,
            &c.title,
            Some(&c.subtitle),
        );
        // Right-click anywhere on the card opens its menu, even over the play button or a linked name.
        widgets::right_click_menu(&resp)
            .close_behavior(behavior)
            .show(|ui| widgets::card_menu_contents(ui, c, liked, None, acts));
        if play_hit {
            if active.is_none() {
                super::fly_player::launch(ui.ctx(), img, if c.round { 55.0 } else { theme::card_radius() }, &c.thumbs);
            }
            acts.push(match &c.target {
                _ if active.is_some() => Action::TogglePlay,
                Target::Song(t) => Action::Open(Target::Song(t.clone())),
                t => Action::PlayCollection(t.clone(), false),
            });
        } else if resp.clicked() {
            if matches!(c.target, Target::Song(_)) && !pick && active.is_none() {
                super::fly_player::launch(ui.ctx(), img, if c.round { 55.0 } else { theme::card_radius() }, &c.thumbs);
            }
            acts.push(match &c.target {
                Target::Song(t) if pick => Action::TransferPick(t.clone()),
                t => Action::Open(t.clone()),
            });
        }
    });
}

// ------------------------------------------------------------------ album / playlist

fn collection(app: &mut App, ui: &mut Ui, id: &str, now: f64) {
    if app.opened(id).is_none() {
        placeholder(app, ui, now, 1, 232.0);
        return;
    }
    let rows = Rows::new(app, now);
    let downloaded = all_downloaded(app, id);
    let run = app.download_runs.iter().find(|r| r.key == id).map(|r| (r.done, r.total, r.cancelled));
    // A playlist can be kept downloaded, signed in; an album doesn't change, so its Download is enough.
    let kept = app.lists.get(id).filter(|o| app.logged_in && !o.c.is_album).map(|_| app.wants_downloaded(id));
    let Some(o) = app.lists.get(id) else { return };
    // Sorted once all of it is here: until then it plays as it arrives.
    app.find.hold(&app.page, !o.complete);
    let (c, more) = (&o.c, app.receiving(id));
    // A sort of it is under way. None starts while it loads (what's ticked may be stale) or a
    // drag is still being saved (the load after the sort would wait for it).
    let sorting = app.sorting.contains_key(id);
    let busy = sorting || app.lists.loading(id) || app.lists.moving(id);
    // Kept in sync with a Spotify playlist: said by its title.
    let synced = if c.owned && !c.is_album { app.transfer.row_for_playlist(id, &app.backend.api()) } else { None };
    let acts = &mut app.actions;
    let tracks = &c.tracks;
    let is_album = c.is_album;
    let look = &crate::preset::active();
    // Under the art, fading out down the header: one more picture, already loaded for the cover.
    if let Some(a) = look.app.immersive_header {
        let top = ui.cursor().min;
        let band = Rect::from_min_max(pos2(ui.max_rect().left(), top.y), pos2(ui.max_rect().right(), top.y + 340.0));
        // On a pale page the picture stays faint: dark text goes over it.
        let shown = look.app.header_image_alpha.unwrap_or(a) * if theme::light() { 0.35 } else { 1.0 };
        widgets::paint_cover_fill(ui, band, &c.thumbs, theme::with_alpha(Color32::WHITE, shown));
        match look.app.header_gradient {
            Some([from, to]) => super::shell::smooth_vgradient(ui.painter(), band, theme::shade(from), theme::shade(to)),
            None => super::shell::smooth_vgradient(ui.painter(), band, Color32::TRANSPARENT, look.solid()),
        }
        // Feathered into the page at the top and both sides, so the picture has no hard edge.
        let (page, clear) = (look.solid(), Color32::TRANSPARENT);
        let edge = 90.0_f32.min(band.width() / 4.0);
        super::shell::smooth_vgradient(ui.painter(), band.with_max_y(band.top() + 70.0), page, clear);
        super::shell::smooth_hgradient(ui.painter(), band.with_max_x(band.left() + edge), page, clear);
        super::shell::smooth_hgradient(ui.painter(), band.with_min_x(band.right() - edge), clear, page);
    }
    ui.add_space(18.0);
    // Your own playlist's cover opens Edit playlist, where its picture changes too.
    let editable = app.logged_in && !is_album && c.owned && !matches!(id, "LM" | "SE");
    let preview = is_album && !c.thumbs.is_empty();
    ui.horizontal_top(|ui| {
        let (img, img_resp) = ui.allocate_exact_size(Vec2::splat(232.0), if editable || preview { Sense::click() } else { Sense::hover() });
        let hdr_hovered = img_resp.hovered();
        let mut hdr_pose = widgets::interactive_poster_state(ui, img_resp.id.with("hdr-3d"), img, hdr_hovered);
        if look.app.header_art_hover != 1.0 {
            hdr_pose.scale = hdr_pose.scale.max(1.0 + (look.app.header_art_hover - 1.0) * theme::anim_bool(ui.ctx(), "header-art-h", hdr_hovered, 0.2));
        }
        let img_scaled = Rect::from_center_size(img.center(), img.size() * hdr_pose.scale);
        let [sy, sb, sa] = look.app.header_art_shadow.unwrap_or([4.0, 42.0, 0.28]);
        let hdr_shadow = Some([sy, sb.min(44.0), sa * 0.78]);
        let hdr_bleed = widgets::hover_bleed_for(ui, img, &hdr_pose, hdr_shadow);
        let edit_h = if editable { theme::anim_bool(ui.ctx(), img_resp.id.with("edit"), hdr_hovered || img_resp.has_focus(), 0.15) } else { 0.0 };
        {
            let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(hdr_bleed));
            hui.set_clip_rect(hdr_bleed);
            widgets::paint_interactive_poster_opts(&hui, img, &c.thumbs, theme::card_radius() + 2.0, false, 1.0, &hdr_pose, 0.45 * edit_h, 0.15, hdr_shadow);
        }
        if hdr_pose.hover <= 0.01 {
            widgets::download_veil(ui, img_scaled, theme::card_radius() + 2.0, id);
        }
        let img = img_scaled;
        super::dissolve::record_header(ui.ctx(), id, img, theme::card_radius() + 2.0, &c.thumbs, &c.title);
        // Over the download's veil, so the pencil isn't split by it.
        if editable {
            let resp = widgets::named(img_resp, tr!("dialog-edit-playlist")).on_hover_cursor(egui::CursorIcon::PointingHand);
            if edit_h > 0.0 {
                super::vector::pencil(ui, img.center() + hdr_pose.parallax, 36.0, theme::with_alpha(Color32::WHITE, edit_h));
            }
            if resp.clicked() {
                acts.push(Action::EditPlaylist);
            }
        } else if preview {
            let label = tr!("ui-preview-album-cover");
            let resp = widgets::named(img_resp, label).on_hover_cursor(egui::CursorIcon::ZoomIn);
            widgets::focus_ring(ui, &resp, img, theme::card_radius() + 2.0);
            if resp.on_hover_text(label).clicked() {
                acts.push(Action::PreviewAlbumCover(c.thumbs.clone()));
            }
        }
        ui.add_space(26.0);
        ui.vertical(|ui| {
            let full = ui.available_width();
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_max_width(full.min(760.0));
                let kind = if is_album { tr!("ui-album") } else if c.is_show() { tr!("ui-podcast") } else { tr!("transfer-playlist") };
                match &synced {
                    Some(link) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(kind.to_uppercase()).font(theme::semibold(12.0)).color(theme::text_dim()));
                            ui.add_space(4.0);
                            super::transfer::synced_tag(&app.transfer, &app.backend, ui, link, acts);
                        });
                    }
                    None => {
                        ui.label(RichText::new(kind.to_uppercase()).font(theme::semibold(12.0)).color(theme::text_dim()));
                    }
                }
                let hdr_title = widgets::rebrand_text(&c.title);
                ui.label(RichText::new(hdr_title.as_ref()).font(theme::weighted(look.app.header_title_weight, look.app.header_title_px)).color(theme::text()));
                ui.add_space(2.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                widgets::linked_text(ui, r.min, &c.byline(), &c.artists, theme::regular(15.0), theme::text_dim(), r.width(), acts);
                let total: u32 = tracks.iter().filter_map(|t| t.duration).sum();
                if total > 0 {
                    ui.label(
                        RichText::new(format!("{} • {}", c.item_count(tracks.len() as u64), tr!("transfer-minutes", count = total / 60))).font(theme::regular(13.5)).color(theme::text_faint()),
                    );
                }
                if let Some(d) = c.description.as_deref().filter(|d| !d.trim().is_empty()) {
                    ui.add_space(6.0);
                    let trimmed = widgets::rebrand_text(d.trim());
                    let g = widgets::galley_wrapped(ui, &trimmed, theme::regular(13.5), theme::text_dim(), ui.available_width(), 2);
                    ui.label(g.clone());
                    // The rest opens in a dialog: the header stays the same height.
                    if widgets::is_elided(&g, &trimmed) && more_link(ui, crate::tr!("player-more")) {
                        acts.push(Action::Description(hdr_title.into_owned(), trimmed.into_owned()));
                    }
                }
            });
            ui.add_space(16.0);
            // The most these buttons take (Save to library's the widest); below that, the
            // find box takes a line of its own.
            const BUTTONS_W: f32 = 820.0;
            let tools_w = super::find::BOX_W + if is_album { 0.0 } else { SORT_W };
            let beside = full >= BUTTONS_W + tools_w;
            let page = &app.page;
            let (selection, find) = (&mut app.selection, &mut app.find);
            ui.horizontal(|ui| {
                let width = if beside { full - tools_w - 16.0 } else { full };
                ui.allocate_ui_with_layout(vec2(width, 38.0), egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                    let target = if is_album { Target::Album(id.to_owned()) } else { Target::Playlist(id.to_owned()) };
                    play_pill(ui, acts, &target, tracks, find, page);
                    // Played partway and left for something else: on from the song it got
                    // to. Not from its first, which is Play's.
                    if !is_album
                        && widgets::active_state(ui, &target).is_none()
                        && let Some(i) = app.left_lists.at(id).and_then(|at| tracks.iter().position(|t| t.id == at)).filter(|&i| i > 0)
                        && pill(ui, crate::tr!("ui-resume"), Some(icon::HISTORY), false).on_hover_text(tr!("ui-resume-from", title = tracks[i].title.as_str())).clicked()
                    {
                        acts.push(Action::Play(tracks.clone(), i));
                    }
                    if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() && !tracks.is_empty() {
                        acts.push(Action::Shuffle(tracks.clone()));
                    }
                    if !tracks.is_empty() {
                        select_pill(ui, selection, page);
                    }
                    // Liked Music and Episodes for later are the account's own lists: they can't be
                    // saved, removed, edited or deleted.
                    let auto = matches!(id, "LM" | "SE");
                    let is_external = crate::sources::is_external_collection_id(id);
                    if (app.logged_in || is_external) && !auto {
                        let saved = app.saved_external.iter().any(|card| card.target == target)
                            || app.library_saves.is_saved_in_library(&target, app.library.as_ref())
                            || (app.library.is_none()
                                && app.sidebar_cache.as_ref().is_some_and(|v| v.iter().any(|card| card.target == target)));
                        // Saving applies to any non-uploaded album (including Apple Music / Spotify /
                        // Deezer / SoundCloud / Zing MP3) and any non-owned playlist.
                        let can_save = if is_album { !crate::ytm::uploaded(id) } else { !c.owned };
                        if can_save
                            && pill(ui, if saved { crate::tr!("ui-remove-library") } else { crate::tr!("ui-save-library") }, Some(if saved { icon::TRASH_2 } else { icon::SAVE_LIBRARY }), false).clicked()
                        {
                            acts.push(Action::SaveToLibrary(target.clone(), !saved));
                        }
                    }
                    if let Some((.., true)) = run {
                        // Cancelled: the songs on their way finish first.
                        pill(ui, crate::tr!("ui-stopping"), None, false);
                    } else if let Some((done, total, _)) = run {
                        if pill(ui, &tr!("ui-download-progress", done = done, total = total), Some(icon::X), false).on_hover_text(crate::tr!("ui-cancel-download")).clicked() {
                            acts.push(Action::CancelDownload(id.to_owned()));
                        }
                    } else if downloaded {
                        let tip = if c.is_show() { tr!("ui-all-episodes-downloaded") } else { tr!("ui-all-downloaded") };
                        pill(ui, crate::tr!("ui-downloaded"), Some(icon::CHECK), false).on_hover_text(tip);
                    } else if !tracks.is_empty() && pill(ui, crate::tr!("settings-download"), Some(icon::DOWNLOAD), false).clicked() {
                        // A whole list goes as it is; a partial one is fetched in full by the backend.
                        acts.push(Action::DownloadMany(Some(target.clone()), c.title.clone(), o.complete.then(|| tracks.clone())));
                    }
                    // Only your own playlists can be edited or deleted (mixes and others' playlists can't).
                    let own = app.logged_in && !auto && !is_album && c.owned;
                    // In the sidebar (a playlist or saved album in the library), or left out of it.
                    let in_sidebar = app.library.as_ref().is_some_and(|l| {
                        l.playlists.iter().any(|card| card.target == target)
                            || l.albums.iter().any(|card| card.target == target)
                    }) || app.saved_external.iter().any(|card| card.target == target);
                    let hidden = in_sidebar.then(|| app.hidden.iter().any(|h| h == id));
                    let more = widgets::more_pill(ui, crate::tr!("ui-more-options"));
                    widgets::menu_popup(&more).show(|ui| {
                        widgets::menu_body(ui, 190.0);
                        if !tracks.is_empty() {
                            if widgets::menu_action(ui, Some(icon::SKIP_FORWARD), crate::tr!("player-play-next")) {
                                acts.push(Action::QueueCollection(target.clone(), true));
                            }
                            if widgets::menu_action(ui, Some(icon::LIST_MUSIC), crate::tr!("ui-add-queue")) {
                                acts.push(Action::QueueCollection(target.clone(), false));
                            }
                        }
                        if super::actions::shareable(&target) && widgets::menu_action(ui, Some(icon::LINK), crate::tr!("ui-share")) {
                            acts.push(Action::Share(target.clone()));
                        }
                        if (crate::downloads::has_list_folder(id) || crate::downloads::any_listed(tracks))
                            && widgets::menu_action(ui, Some(icon::FOLDER_OPEN), tr!("widget-show-in-folder"))
                        {
                            crate::downloads::show_list(id, tracks);
                        }
                        if let Some(kept) = kept
                            && widgets::menu_action(ui, Some(if kept { icon::CHECK } else { icon::DOWNLOAD }), crate::tr!("ui-keep-downloaded"))
                        {
                            acts.push(Action::KeepDownloaded(id.to_owned(), !kept));
                        }
                        if let Some(hidden) = hidden
                            && widgets::menu_action(ui, None, if hidden { crate::tr!("widget-show-in-sidebar") } else { crate::tr!("widget-hide-from-sidebar") })
                        {
                            acts.push(Action::HideInSidebar(id.to_owned(), !hidden));
                        }
                        if own {
                            if widgets::menu_action(ui, Some(icon::SETTINGS), crate::tr!("ui-edit")) { acts.push(Action::EditPlaylist); }
                            if widgets::menu_action(ui, Some(icon::USERS), crate::tr!("ui-collaborate")) { acts.push(Action::Collaborate); }
                            if widgets::menu_action(ui, Some(icon::TRASH_2), crate::tr!("ui-delete")) { acts.push(Action::DeletePlaylist); }
                        }
                    });
                });
                if beside {
                    find_tools(ui, find, selection, page, tracks, &c.sorts, busy, sorting, acts, true);
                }
            });
            if !beside {
                ui.add_space(10.0);
                find_tools(ui, find, selection, page, tracks, &c.sorts, busy, sorting, acts, false);
            }
        });
    });
    ui.add_space(26.0);
    let number = |i: usize, t: &Track| is_album.then(|| t.track_nr.map_or(i + 1, |n| n as usize));
    let own = app.logged_in && c.owned && !is_album;
    // Only with all of it here and no load that would bring the old order back.
    // And in the custom order, not one of YouTube Music's sorts.
    let movable = own && o.complete && !app.lists.loading(id) && !matches!(id, "LM" | "SE") && c.sorts.iter().all(|s| !s.on || s.manual);
    list(ui, &rows, &app.liked, tracks, !is_album, number, ListCtx { sel: &mut app.selection, find: &app.find, drag: &mut app.row_drag, movable, page: &app.page, own, album_artists: if is_album { &c.artists } else { &[] } }, acts);
    if more {
        widgets::skeleton_rows(ui, now, 3);
    }
}

/// Whether every song of a fully loaded album or playlist is downloaded; worked out once
/// per list (its songs and the downloads folder) and kept until a download changes it.
fn all_downloaded(app: &mut App, id: &str) -> bool {
    use std::hash::{Hash, Hasher};
    let Some(o) = app.lists.get(id).filter(|o| o.complete) else { return false };
    // Not while it downloads: its files land one by one, and the run says how far it is.
    if app.download_runs.iter().any(|r| r.key == id) {
        return false;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::downloads::folder().hash(&mut h);
    crate::downloads::looks().hash(&mut h);
    o.c.tracks.iter().for_each(|t| t.id.hash(&mut h));
    let seen = h.finish();
    if let Some(&(s, all)) = app.all_downloaded.get(id)
        && s == seen
    {
        return all;
    }
    let all = !o.c.tracks.is_empty() && crate::downloads::all_listed(&o.c.tracks);
    app.all_downloaded.insert(id.to_owned(), (seen, all));
    all
}

/// The cover of an album or playlist being downloaded, from its kept copy or its card.
fn run_thumbs<'a>(app: &'a App, key: &str) -> &'a [crate::model::Thumb] {
    if let Some(o) = app.opened(key) {
        return &o.c.thumbs;
    }
    let lib = app.library.iter().flat_map(|l| l.playlists.iter().chain(&l.albums));
    lib.chain(app.sidebar_cache.iter().flatten())
        .find(|c| matches!(&c.target, Target::Album(id) | Target::Playlist(id) if id == key))
        .map_or(&[], |c| &c.thumbs)
}

/// A download of many songs in Library › Downloads: its cover (veiled as it goes), its
/// name, how far it's got, and a button to cancel it. True when cancelled.
fn download_run(ui: &mut Ui, r: &crate::backend::DownloadRun, thumbs: &[crate::model::Thumb], width: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme::corner(10.0), theme::glass(0.04));
    let img = Rect::from_min_size(rect.min + vec2(10.0, 10.0), Vec2::splat(44.0));
    if r.title.is_empty() {
        p.rect_filled(img, theme::thumb_radius(), theme::glass_panel(0.07));
        widgets::icon_at(ui, img.center(), icon::DOWNLOAD, 20.0, theme::text_dim());
    } else {
        paint_cover(ui, img, thumbs, theme::thumb_radius(), 1.0);
        widgets::download_veil(ui, img, theme::thumb_radius(), &r.key);
    }
    let close = Rect::from_center_size(pos2(rect.right() - 26.0, rect.center().y), Vec2::splat(32.0));
    let x = img.right() + 14.0;
    let w = close.left() - 14.0 - x;
    let title = if r.title.is_empty() { crate::tr!("ui-selected-songs") } else { &r.title };
    widgets::text_at(ui, pos2(x, rect.top() + 11.0), title, theme::semibold(14.0), theme::text(), w);
    widgets::text_at(ui, pos2(x, rect.top() + 30.0), &if r.cancelled { crate::tr!("ui-stopping").to_owned() } else { tr!("ui-download-count-progress", done = r.done, total = r.total) }, theme::regular(12.5), theme::text_dim(), w);
    let bar = Rect::from_min_size(pos2(x, rect.bottom() - 12.0), vec2(w, 3.0));
    let f = theme::anim(ui.ctx(), ("download-run-bar", &r.key), r.done as f32 / r.total.max(1) as f32, 0.4);
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    p.rect_filled(bar, 1.5, theme::glass(0.1));
    p.rect_filled(Rect::from_min_size(bar.min, vec2(w * f, bar.height())), 1.5, accent);
    if r.cancelled {
        return false;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(close));
    widgets::icon_button(&mut child, icon::X, 16.0, crate::tr!("ui-cancel-download"), false).clicked()
}

// ------------------------------------------------------------------ artist

fn artist(app: &mut App, ui: &mut Ui, id: &str, now: f64) {
    if app.artist.as_ref().is_none_or(|a| a.id != id) {
        placeholder(app, ui, now, 2, CARD);
        return;
    }
    let rows = Rows::new(app, now);
    let accent = app.accent_color();
    let Some(a) = &mut app.artist else { return };
    let subscribing = app.subscriptions.busy();
    let acts = &mut app.actions;
    let drag = &mut app.row_drag;
    let top: Vec<Track> = a.top.iter().filter(|t| rows.shows(t)).cloned().collect();
    let top = &top;
    // Videos stand in for Top songs on a channel with none shown (a user channel, a cover
    // artist), whose page would be empty without them; an artist's page has its songs.
    let videos: Vec<&Card> = if top.is_empty() {
        a.videos.iter().filter(|c| !matches!(&c.target, Target::Song(t) if !rows.shows(t))).collect()
    } else {
        Vec::new()
    };
    let header_tracks: Vec<Track> = if !top.is_empty() {
        top.clone()
    } else {
        videos.iter().filter_map(|c| match &c.target {
            Target::Song(t) => Some(t.clone()),
            _ => None,
        }).collect()
    };
    // An artist of your uploads: all your songs by them, as on the website.
    let uploaded = crate::ytm::uploaded(id);
    // Hero banner fading into the page.
    let w = ui.available_width();
    let hero_h = (w * 0.34).clamp(240.0, 380.0);
    let (hero, _) = ui.allocate_exact_size(vec2(w, hero_h), Sense::hover());
    if let Some(t) = a.banner.iter().max_by_key(|t| t.width) {
        let img_ratio = if t.height > 0 { t.width as f32 / t.height as f32 } else { 16.0 / 9.0 };
        // Cover-fit: crop the image's top band to the hero's aspect.
        let vis_h = (img_ratio / (w / hero_h)).min(1.0);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, vis_h));
        ui.painter().rect_filled(hero, theme::corner(14.0), theme::glass_panel(0.07));
        widgets::paint_remote(ui, &t.url, hero, theme::corner(14.0), uv, Color32::WHITE);
    } else {
        ui.painter().rect_filled(hero, theme::corner(14.0), theme::with_alpha(accent, 0.25));
    }
    // The theme's darkening, fading in from 40 px above the middle; its top alpha reaches up
    // to the banner's top edge instead of starting there in a hard line.
    let [from, to] = crate::preset::active().app.header_gradient.unwrap_or([0.0, 0.85]).map(|a| a.clamp(0.0, 1.0));
    let wash = egui::Rangef::new(hero.center().y - 40.0, hero.bottom());
    super::shell::picture_wash(ui.painter(), hero, egui::CornerRadius::same(theme::corner(14.0) as u8), theme::corner(14.0), wash, from, to);
    let base = hero.left_bottom() + vec2(28.0, -30.0);
    // Behind the name and the subscriber count, at least as dark as the default darkening has
    // it, so they read on a pale picture whatever the theme's darkening leaves there. What
    // that takes on top of the theme's, wherever it's needed at all, only grows further down,
    // so a row just under the count (descenders and all) says how much: held from the name's
    // top down, fading in above it.
    let t = egui::remap_clamp(base.y - 10.0, wash.min..=wash.max, 0.0..=1.0);
    let scrim = 1.0 - (1.0 - 0.85 * t) / (1.0 - egui::lerp(from..=to, t)).max(1e-3);
    if scrim > 0.002 {
        super::shell::picture_wash(ui.painter(), hero, egui::CornerRadius::same(theme::corner(14.0) as u8), theme::corner(14.0), egui::Rangef::new(base.y - 210.0, base.y - 110.0), 0.0, scrim);
    }
    ui.painter().text(base - vec2(0.0, 44.0), Align2::LEFT_BOTTOM, &a.name, theme::bold(58.0), Color32::WHITE);
    let numbers: Vec<String> = [
        a.subscribers.map(|s| crate::tr!("status-subscribers", count = s, shown = crate::i18n::decimal(&compact(s)))),
        a.monthly_audience.map(|m| crate::tr!("status-monthly-audience", count = m, shown = crate::i18n::decimal(&compact(m)))),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !numbers.is_empty() {
        ui.painter().text(base - vec2(0.0, 18.0), Align2::LEFT_BOTTOM, numbers.join(" • "), theme::regular(14.0), theme::text_dim());
    }
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        play_pill(ui, acts, &Target::Artist(id.to_owned()), &header_tracks, &app.find, &app.page);
        if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() && !header_tracks.is_empty() {
            acts.push(Action::Shuffle(header_tracks.clone()));
        }
        // Greyed out while a subscribe or unsubscribe runs: a click then wouldn't count.
        if a.channel_id.is_some()
            && ui.add_enabled_ui(!subscribing, |ui| pill(ui, if a.subscribed { crate::tr!("ui-subscribed") } else { crate::tr!("ui-subscribe") }, None, false)).inner.clicked()
        {
            acts.push(Action::Subscribe(!a.subscribed));
        }
    });
    if !top.is_empty() {
        ui.add_space(26.0);
        ui.horizontal(|ui| {
            let title = if uploaded { crate::tr!("nav-songs") } else { crate::tr!("nav-top-songs") };
            ui.label(RichText::new(title.to_uppercase()).font(theme::display(21.0)).extra_letter_spacing(0.5).color(theme::text()));
            if let Some(pl) = &a.top_playlist {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill(ui, crate::tr!("nav-show-all"), None, false).clicked() {
                        acts.push(Action::Open(Target::Playlist(pl.clone())));
                    }
                });
            }
        });
        ui.add_space(12.0);
        let plays_col = top.iter().take(5).any(|t| t.plays.is_some());
        // They can be dragged onto a playlist in the sidebar.
        let list = egui::Id::unique(("artist-top", id));
        // Two columns on a wide page, in the themes that have them.
        let cols = crate::preset::active().app.top_songs_cols.clamp(1, 2) as usize;
        if cols == 2 && !uploaded && ui.available_width() >= 900.0 {
            let shown = top.len().min(8);
            ui.columns(2, |c| {
                for (i, t) in top.iter().enumerate().take(shown) {
                    c[i % 2].push_id(i, |ui| {
                        row_drag::grip(ui, drag, list, i, t);
                        let o = RowOpts { plays_col: false, ..rows.opts(&app.liked, t, None, true) };
                        if track_row(ui, t, &o, acts).clicked() {
                            acts.push(Action::Play(top.clone(), i));
                        }
                    });
                }
            });
        } else {
        for (i, t) in top.iter().enumerate().take(if uploaded { top.len() } else { 5 }) {
            // Its own scope, so a picked-up row dims alone.
            ui.push_id(i, |ui| {
                row_drag::grip(ui, drag, list, i, t);
                let o = RowOpts { plays_col, ..rows.opts(&app.liked, t, None, true) };
                if track_row(ui, t, &o, acts).clicked() {
                    acts.push(Action::Play(top.clone(), i));
                }
            });
        }
        }
        row_drag::carry(ui, drag, list);
    }
    for (i, shelf) in a.releases.iter_mut().enumerate() {
        let row_id = format!("a-releases-{id}-{i}");
        let title = if shelf.title.is_empty() { crate::tr!("nav-albums-singles") } else { &shelf.title };
        let more = matches!(shelf.load, ArtistReleaseLoad::Ready(_));
        let reached_end = release_card_row(ui, &row_id, title, &shelf.cards, acts, more);
        let clicked = ui.push_id(&row_id, |ui| match shelf.load {
            ArtistReleaseLoad::Ready(_) => pill(ui, crate::tr!("nav-more-releases"), None, false).clicked() || reached_end,
            ArtistReleaseLoad::Loading(_) => {
                ui.label(crate::tr!("ui-loading"));
                false
            }
            ArtistReleaseLoad::Failed(_) => pill(ui, crate::tr!("ui-try-again"), None, false).on_hover_text(crate::tr!("nav-load-failed")).clicked(),
            ArtistReleaseLoad::Exhausted => false,
        }).inner;
        if clicked && let Some(source) = shelf.start() {
            app.backend.request(crate::backend::Req::ArtistReleases { id: a.id.clone(), asked: a.asked, shelf: i, source });
        }
    }
    if !videos.is_empty() {
        cards_shelf(ui, &app.liked, acts, &format!("a-videos-{id}"), crate::tr!("nav-videos"), None, None, &videos, None);
    }
    // Their songs you've saved, less those hidden as explicit.
    let library: Vec<&Card> = a.library.iter().filter(|c| !matches!(&c.target, Target::Song(t) if !rows.shows(t))).collect();
    if !library.is_empty() {
        cards_shelf(ui, &app.liked, acts, &format!("a-lib-{id}"), crate::tr!("nav-from-library"), None, None, &library, None);
        // The shelf's songs as one queue: the cards only play one each.
        let songs: Vec<Track> = library.iter().filter_map(|c| if let Target::Song(t) = &c.target { Some(t.clone()) } else { None }).collect();
        if !songs.is_empty() {
            ui.push_id(("a-lib-play", id), |ui| ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), false).clicked() {
                    acts.push(Action::Play(songs.clone(), 0));
                }
                if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                    acts.push(Action::Shuffle(songs));
                }
            }));
        }
    }
    card_row(ui, &format!("a-pl-{id}"), crate::tr!("nav-featured-on"), &a.playlists, acts);
    card_row(ui, &format!("a-sim-{id}"), crate::tr!("nav-similar-artists"), &a.similar, acts);
    if let Some(d) = a.description.as_deref().filter(|d| !d.trim().is_empty()) {
        shelf_header(ui, crate::tr!("settings-about"), None, None, None);
        let trimmed = d.trim();
        let (font, width) = (theme::regular(14.5), ui.available_width().min(820.0));
        let g = widgets::galley_wrapped(ui, trimmed, font.clone(), theme::text_dim(), width, 8);
        if !widgets::is_elided(&g, trimmed) {
            ui.add(egui::Label::new(g).selectable(true));
            return;
        }
        // It's the page's last part, so it opens where it is.
        let open_id = egui::Id::unique(("artist-about-open", id));
        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        let g = if open { widgets::galley_wrapped(ui, trimmed, font, theme::text_dim(), width, usize::MAX) } else { g };
        ui.add(egui::Label::new(g).selectable(true));
        if more_link(ui, if open { crate::tr!("player-less") } else { crate::tr!("player-more") }) {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
    }
}

/// "More" (or "Less") under a description cut short, in the text's own size.
fn more_link(ui: &mut Ui, label: &str) -> bool {
    ui.add_space(4.0);
    let g = widgets::galley(ui, label, theme::semibold(13.5), theme::text(), f32::INFINITY);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().hline(r.x_range(), r.bottom() - 1.0, egui::Stroke::new(1.0, theme::text()));
    }
    ui.painter().galley(r.min, g, theme::text());
    resp.clicked()
}

// ------------------------------------------------------------------ library

fn library(app: &mut App, ui: &mut Ui, tab: LibTab, now: f64) {
    page_title(ui, tr!("nav-library"));
    ui.add_space(theme::SPACE_MD);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(theme::SPACE_SM, theme::SPACE_SM);
        let podcasts = app.show_podcasts;
        for t in LibTab::ALL.into_iter().filter(|t| podcasts || *t != LibTab::Podcasts) {
            if chip(ui, t.label(), tab == t).clicked() {
                // Tabs swap in place (no history entry); the current one refreshes.
                if tab == t {
                    app.refresh();
                } else {
                    app.page = Page::Library(t);
                    app.page_loaded();
                }
            }
        }
    });
    ui.add_space(theme::SPACE_MD);
    // Downloads are on this computer; the rest is the account's.
    if !app.logged_in && tab != LibTab::Downloads {
        ui.add_space(theme::SPACE_SM);
        widgets::note(ui, crate::tr!("nav-library-sign-in"), theme::type_subtitle(), theme::text_subtitle());
        ui.add_space(theme::SPACE_MD);
        if pill(ui, crate::tr!("settings-sign-in-with-google"), Some(icon::CIRCLE_USER), true).clicked() {
            app.start_sign_in(ui.ctx());
        }
        return;
    }
    // `side`: the pinned and the hidden, on Library › Playlists, where playlists are pinned or hidden.
    let grid = |ui: &mut Ui, cards: &[Card], order: &[usize], side: Option<(&[String], &[String])>, acts: &mut Vec<Action>| {
        let g = arrive::group(ui, "library-grid");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_CARD, 20.0);
            for (k, &i) in order.iter().enumerate() {
                let pin = side.map(|(pinned, hidden)| {
                    let has = |list: &[String]| matches!(&cards[i].target, Target::Playlist(id) | Target::Album(id) if list.contains(id));
                    widgets::Side { pinned: has(pinned), hidden: has(hidden) }
                });
                arrive::item(ui, g, k, 16.0, |ui| card(ui, &cards[i], CARD, false, pin, acts));
            }
        });
    };
    let rows = Rows::new(app, now);
    let plain = |_: usize, _: &Track| None;
    match tab {
        LibTab::History => {
            if app.history.is_none() {
                placeholder(app, ui, now, 1, 48.0);
                return;
            }
            let Some(h) = &app.history else { return };
            ui.horizontal(|ui| find_box_right(ui, &mut app.find, &mut app.selection, &app.page, h));
            ui.add_space(8.0);
            list(ui, &rows, &app.liked, h, true, plain, ListCtx { sel: &mut app.selection, find: &app.find, drag: &mut app.row_drag, movable: false, page: &app.page, own: false, album_artists: &[] }, &mut app.actions);
        }
        LibTab::Uploads => {
            ui.horizontal(|ui| {
                if pill(ui, crate::tr!("nav-upload-music"), Some(icon::UPLOAD), true).clicked() {
                    app.pick_uploads(ui.ctx());
                }
                if app.uploads.as_ref().is_some_and(|u| !u.is_empty()) {
                    if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                        app.actions.push(Action::Shuffle(app.uploads.clone().unwrap_or_default()));
                    }
                    // Picked songs download together from the selection bar.
                    select_pill(ui, &mut app.selection, &app.page);
                }
                if let Some(up) = &app.uploads {
                    find_box_right(ui, &mut app.find, &mut app.selection, &app.page, up);
                }
            });
            ui.add_space(theme::SPACE_SM);
            ui.label(RichText::new(crate::tr!("nav-upload-drop")).font(theme::type_subtitle()).color(theme::text_subtitle()));
            ui.add_space(theme::SPACE_MD);
            if app.uploads.is_none() {
                placeholder(app, ui, now, 1, 48.0);
                return;
            }
            let Some(up) = &app.uploads else { return };
            if up.is_empty() {
                ui.add_space(20.0);
                ui.label(RichText::new(crate::tr!("nav-no-uploads")).color(theme::text_dim()));
            }
            list(ui, &rows, &app.liked, up, true, plain, ListCtx { sel: &mut app.selection, find: &app.find, drag: &mut app.row_drag, movable: false, page: &app.page, own: false, album_artists: &[] }, &mut app.actions);
        }
        LibTab::Downloads => {
            if super::offline_playlists::draw(app, ui, &rows) {
                return;
            }
            let Some(songs) = &app.downloads else { return };
            ui.horizontal(|ui| {
                if !songs.is_empty() {
                    if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                        app.actions.push(play_all(&app.find, &app.page, songs));
                    }
                    if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                        app.actions.push(Action::Shuffle(songs.clone()));
                    }
                }
                if pill(ui, crate::tr!("nav-open-folder"), Some(icon::FOLDER_OPEN), false).clicked() {
                    crate::downloads::open_folder();
                }
                if !songs.is_empty() {
                    select_pill(ui, &mut app.selection, &app.page);
                    find_box_right(ui, &mut app.find, &mut app.selection, &app.page, songs);
                }
            });
            // Side by side, as many to a line as fit at 280 wide or more.
            let mut cancel = None;
            let (gap, full) = (8.0, ui.available_width());
            let cols = (((full + gap) / (280.0 + gap)).floor() as usize).max(1);
            let w = (full - gap * (cols - 1) as f32) / cols as f32;
            for line in app.download_runs.chunks(cols) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for r in line {
                        if download_run(ui, r, run_thumbs(app, &r.key), w) {
                            cancel = Some(r.key.clone());
                        }
                    }
                });
            }
            if let Some(key) = cancel {
                app.actions.push(Action::CancelDownload(key));
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(crate::tr!("nav-offline-downloads"))
                    .font(theme::regular(13.0))
                    .color(theme::text_dim()),
            );
            ui.add_space(12.0);
            if songs.is_empty() {
                ui.add_space(20.0);
                ui.label(RichText::new(crate::tr!("nav-no-downloads")).color(theme::text_dim()));
                return;
            }
            list(ui, &rows, &app.liked, songs, true, plain, ListCtx { sel: &mut app.selection, find: &app.find, drag: &mut app.row_drag, movable: false, page: &app.page, own: false, album_artists: &[] }, &mut app.actions);
        }
        // Liked Music, and the songs saved to the library: kept like any playlist.
        LibTab::Songs | LibTab::Saved => {
            let is_liked_tab = tab == LibTab::Songs;
            let id = if is_liked_tab { super::LIKED_MUSIC } else { super::LIBRARY_SONGS };
            let syncing_liked = is_liked_tab && app.lists.loading(super::LIKED_MUSIC);
            if app.opened(id).is_none() {
                if is_liked_tab && !syncing_liked {
                    ui.horizontal(|ui| {
                        if pill(ui, "Đồng bộ Muziz", Some(icon::REPEAT), false).clicked() {
                            if app.logged_in {
                                app.settle();
                                app.ratings.refresh();
                                app.request_liked(true);
                                app.toast("Đang đồng bộ Bài hát đã thích từ Muziz...");
                            } else {
                                app.toast("Hãy đăng nhập Muziz trong Cài đặt để đồng bộ");
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
                placeholder(app, ui, now, 1, 48.0);
                return;
            }
            let more = app.receiving(id);
            let server_liked_empty = app.lists.server_liked_empty;
            let mut sync_ytm = false;
            let mut open_ytm = false;
            {
                let Some(o) = app.lists.get(id) else { return };
                let complete = o.complete;
                app.find.hold(&app.page, !complete);
                let liked = &o.c.tracks;
                if !liked.is_empty() || is_liked_tab {
                    ui.horizontal(|ui| {
                        if !liked.is_empty() {
                            if pill(ui, crate::tr!("ui-play"), Some(icon::PLAY), true).clicked() {
                                app.actions.push(play_all(&app.find, &app.page, liked));
                            }
                            if pill(ui, crate::tr!("ui-shuffle"), Some(icon::SHUFFLE), false).clicked() {
                                app.actions.push(Action::Shuffle(liked.clone()));
                            }
                            select_pill(ui, &mut app.selection, &app.page);
                        }
                        if is_liked_tab {
                            let label = if syncing_liked { "Đang đồng bộ..." } else { "Đồng bộ Muziz" };
                            if pill(ui, label, Some(icon::REPEAT), false).clicked() && !syncing_liked {
                                sync_ytm = true;
                            }
                        }
                        if !liked.is_empty() {
                            find_box_right(ui, &mut app.find, &mut app.selection, &app.page, liked);
                        }
                    });
                    ui.add_space(10.0);
                }
                if liked.is_empty() && complete {
                    ui.add_space(10.0);
                    ui.label(RichText::new(crate::tr!("nav-empty")).color(theme::text_dim()));
                }
                list(ui, &rows, &app.liked, liked, true, plain, ListCtx { sel: &mut app.selection, find: &app.find, drag: &mut app.row_drag, movable: false, page: &app.page, own: false, album_artists: &[] }, &mut app.actions);
                let show_yt_liked_card = is_liked_tab && complete && (server_liked_empty || liked.is_empty());
                if show_yt_liked_card {
                    ui.add_space(16.0);
                    let frame = egui::Frame::new()
                        .fill(theme::surface_fill())
                        .stroke(egui::Stroke::new(1.0, theme::glass(0.10)))
                        .corner_radius(theme::corner(14.0))
                        .inner_margin(egui::Margin::symmetric(16, 12));
                    frame.show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(680.0));
                        ui.label(
                            RichText::new("Đồng bộ bài hát đã thích từ Muziz")
                                .font(theme::semibold(13.5))
                                .color(theme::text()),
                        );
                        ui.add_space(4.0);
                        let desc = if server_liked_empty {
                            "Tài khoản hiện chưa trả về các bài/MV bạn từng thích trên YouTube (có thể mục \"Hiển thị nhạc bạn đã thích trên YouTube\" trong Cài đặt tài khoản đang tắt). Nếu bạn vừa bấm thích bài hát mới, hãy bấm Đồng bộ ngay."
                        } else {
                            "Nếu bạn vừa bấm thích bài hát mới nhưng chưa thấy xuất hiện tại đây, hãy bấm Đồng bộ ngay để cập nhật lại danh sách."
                        };
                        ui.label(
                            RichText::new(desc)
                                .font(theme::regular(12.0))
                                .color(theme::text_dim()),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let sync_label = if syncing_liked { "Đang đồng bộ..." } else { "Đồng bộ ngay" };
                            if pill(ui, sync_label, Some(icon::REPEAT), true).clicked() && !syncing_liked {
                                sync_ytm = true;
                            }
                            if pill(ui, "Mở Cài đặt Muziz", Some(icon::LINK), false).clicked() {
                                open_ytm = true;
                            }
                        });
                    });
                }
            }
            if open_ytm {
                ui.ctx().open_url(egui::OpenUrl::new_tab("https://music.youtube.com/"));
            }
            if sync_ytm {
                if app.logged_in {
                    app.settle();
                    app.ratings.refresh();
                    app.request_liked(true);
                    app.toast("Đang đồng bộ Bài hát đã thích từ Muziz...");
                } else {
                    app.toast("Hãy đăng nhập Muziz trong Cài đặt để đồng bộ");
                }
            }
            if more {
                widgets::skeleton_rows(ui, now, 3);
            }
        }
        _ => {
            if app.library.is_none() {
                placeholder(app, ui, now, 2, CARD);
                return;
            }
            let Some(lib) = &app.library else { return };
            let filtered_cards: Vec<Card>;
            let cards: &[Card] = match tab {
                LibTab::Playlists => {
                    // Auto-generated "Liked Music" ("LM") already has its own dedicated Library tab;
                    // respect `yt_sync_library` while always keeping locally saved external playlists.
                    filtered_cards = lib
                        .playlists
                        .iter()
                        .filter(|c| {
                            !matches!(&c.target, Target::Playlist(id) if id == super::LIKED_MUSIC)
                                && (app.yt_sync_library
                                    || matches!(&c.target, Target::Playlist(id) if crate::sources::is_external_collection_id(id)))
                        })
                        .cloned()
                        .collect();
                    &filtered_cards
                }
                LibTab::Albums => {
                    if app.yt_sync_library {
                        &lib.albums
                    } else {
                        filtered_cards = lib
                            .albums
                            .iter()
                            .filter(|c| matches!(&c.target, Target::Album(id) if crate::sources::is_external_collection_id(id)))
                            .cloned()
                            .collect();
                        &filtered_cards
                    }
                }
                LibTab::Artists => &lib.artists,
                LibTab::Podcasts => &lib.podcasts,
                LibTab::Songs | LibTab::Saved | LibTab::History | LibTab::Uploads | LibTab::Downloads => unreachable!(),
            };
            let page = &app.page;
            ui.horizontal(|ui| {
                if tab == LibTab::Playlists && pill(ui, crate::tr!("ui-new-playlist"), None, false).clicked() {
                    app.actions.push(Action::NewPlaylist(Vec::new()));
                }
                if !cards.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| sort_pill(ui, &mut app.find, page));
                }
            });
            ui.add_space(14.0);
            // A part that didn't load is empty only for now, so it gets no message.
            let failed = match tab {
                LibTab::Albums => lib.albums_failed,
                LibTab::Artists => lib.artists_failed,
                _ => false,
            };
            if tab != LibTab::Playlists && cards.is_empty() && !failed {
                ui.add_space(20.0);
                ui.label(RichText::new(crate::tr!("nav-empty")).color(theme::text_dim()));
            }
            let side = matches!(tab, LibTab::Playlists | LibTab::Albums).then_some((app.pinned.as_slice(), app.hidden.as_slice()));
            let order = super::collections::pinned_first(side.map_or(&[][..], |s| s.0), cards, app.find.cards(page, cards));
            grid(ui, cards, &order, side, &mut app.actions);
        }
    }
}

// ------------------------------------------------------------------ settings

/// Settings' categories, streamlined and grouped by function down the side of its sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum SettingsTab {
    #[default]
    Account,
    YouTube,
    Appearance,
    Mini,
    Playback,
    Sound,
    Lyrics,
    General,
    About,
}


impl SettingsTab {
    /// In the order they're listed: Accounts -> Look -> Listening -> App.
    pub(super) const ALL: [Self; 9] = [
        Self::Account,
        Self::YouTube,
        Self::Appearance,
        Self::Mini,
        Self::Playback,
        Self::Sound,
        Self::Lyrics,
        Self::General,
        Self::About,
    ];

    /// The categories under their group's heading (Accounts -> Look -> Listening -> App).
    fn groups() -> [(&'static str, &'static [Self]); 4] {
        use SettingsTab::*;
        [
            (tr!("settings-group-accounts"), &[Account, YouTube]),
            (tr!("settings-group-look"), &[Appearance, Mini]),
            (tr!("settings-group-listening"), &[Playback, Sound, Lyrics]),
            (tr!("settings-group-app"), &[General, About]),
        ]
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Account => tr!("settings-account"),
            Self::YouTube => "YouTube",
            Self::Appearance => tr!("settings-appearance"),
            Self::Mini => tr!("settings-mini-player"),
            Self::Playback => tr!("settings-playback"),
            Self::Sound => tr!("settings-sound"),
            Self::Lyrics => tr!("settings-lyrics"),
            Self::General => tr!("settings-general"),
            Self::About => tr!("settings-about"),
        }
    }

    fn paint_icon(self, ui: &Ui, center: egui::Pos2, size: f32, color: Color32, selected: bool) {
        use super::svg_icon::solar;
        match self {
            Self::Account => widgets::icon_at(ui, center, icon::USER, size, color),
            Self::YouTube => solar::paint_videos(ui, center, size, color),
            Self::Appearance => solar::paint_appearance(ui, center, size, color),
            Self::Mini => solar::paint_widget(ui, center, size, color),
            Self::Playback => widgets::icon_at(ui, center, icon::PLAY, size, color),
            Self::Sound => widgets::icon_at(ui, center, icon::VOLUME_2, size, color),
            Self::Lyrics => widgets::lyrics_icon(ui, center, size, selected, color),
            Self::General => widgets::icon_at(ui, center, icon::SETTINGS, size, color),
            Self::About => solar::paint_about(ui, center, size, color),
        }
    }

    #[allow(dead_code)]
    fn badge_color(self) -> Color32 {
        match self {
            Self::Account => Color32::from_rgb(99, 99, 102),
            Self::YouTube => Color32::from_rgb(255, 59, 48),
            Self::Appearance => Color32::from_rgb(56, 56, 62),
            Self::Mini => Color32::from_rgb(10, 132, 255),
            Self::Playback => Color32::from_rgb(255, 55, 95),
            Self::Sound => Color32::from_rgb(255, 69, 58),
            Self::Lyrics => Color32::from_rgb(255, 45, 85),
            Self::General => Color32::from_rgb(142, 142, 147),
            Self::About => Color32::from_rgb(108, 108, 116),
        }
    }

    fn summary(self, app: &App) -> &'static str {
        match self {
            Self::Account => {
                if app.logged_in {
                    if cfg!(windows) { tr!("settings-signed-in-desc") } else { tr!("settings-signed-in-desc-system") }
                } else {
                    tr!("settings-not-signed-in-desc")
                }
            }
            Self::YouTube => "Đăng nhập tài khoản YouTube để giữ phát nhạc ổn định và đồng bộ thư viện.",
            Self::Appearance => tr!("settings-group-look"),
            Self::Mini => tr!("settings-mini-pill-opacity-desc"),
            Self::Playback => tr!("settings-gapless-playback-desc"),
            Self::Sound => tr!("settings-equalizer-desc"),
            Self::Lyrics => tr!("settings-lyrics-sources-note"),
            Self::General => tr!("settings-group-app"),
            Self::About => tr!("settings-about-tagline"),
        }
    }
}

// Liner Settings palette: obsidian sidebar (#0A0A0A) + floating matte right pane (#141414) + elevated cards (#1C1C1C).
const LINER_BG: Color32 = Color32::from_rgb(10, 10, 10);
const LINER_PANE: Color32 = Color32::from_rgb(20, 20, 20);
const LINER_CARD: Color32 = Color32::from_rgb(28, 28, 28);
const LINER_SEARCH: Color32 = Color32::from_rgb(22, 22, 22);
const LINER_NAV_ACTIVE: Color32 = Color32::from_rgb(31, 31, 31);
const LINER_NAV_HOVER: Color32 = Color32::from_rgb(21, 21, 21);
// App icon dominant cobalt-indigo accent extracted from `assets/icon/icon-macos.png`.
const APP_ICON_ACCENT: Color32 = Color32::from_rgb(98, 92, 238);
const APP_ICON_ACCENT_HOVER: Color32 = Color32::from_rgb(118, 112, 248);
const LINER_ONLINE: Color32 = Color32::from_rgb(16, 185, 129);
const LINER_CONTROL: Color32 = Color32::from_rgb(42, 42, 46);
const LINER_CONTROL_HOVER: Color32 = Color32::from_rgb(54, 54, 58);

thread_local! {
    static IN_SETTINGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn in_settings_ui() -> bool {
    IN_SETTINGS.get()
}

/// What Settings' search box is looking for, for the frame being drawn. Only Settings
/// sets it, so the rows and cards other pages borrow stay as they are.
#[derive(Default)]
struct SettingsFilter {
    words: Vec<String>,
    /// The section and category being drawn, which count as part of each row's text.
    section: String,
    tab: &'static str,
    /// What's shown so far, in this section and on the whole page.
    in_section: usize,
    total: usize,
}

thread_local! {
    static FILTER: RefCell<SettingsFilter> = RefCell::default();
}

/// Every word is in `text` or the name of its section, as it's spelt there or in either
/// spelling. As spelt, so a word half typed ("colou") still finds "colours". `words` are
/// lowercase.
fn words_match(words: &[String], section: &str, text: &str) -> bool {
    words_in(words, section, text, false)
}

/// [`words_match`] for a theme's card. Its description is prose, which has a short word
/// inside a longer one often ("mini" in "Minimal"), so there a short word must be a
/// whole one.
fn theme_match(words: &[String], section: &str, text: &str) -> bool {
    words_in(words, section, text, true)
}

fn words_in(words: &[String], section: &str, text: &str, whole: bool) -> bool {
    let (section, text) = (section.to_lowercase(), text.to_lowercase());
    let (section_one, text_one) = (one_spelling(&section), one_spelling(&text));
    words.iter().enumerate().all(|(i, w)| {
        let (one, last) = (one_spelling(w), i + 1 == words.len());
        let found = |s: &&String, w: &str| if whole { word_in(s, w, last) } else { s.contains(w) };
        [&section, &text].iter().any(|s| found(s, w)) || [&section_one, &text_one].iter().any(|s| found(s, &one))
    })
}

/// Whether `w` is in `s`, a short word as a whole one there, or with an "s", unless it's
/// the `last` word, which may be half typed: then as the start of one.
fn word_in(s: &str, w: &str, last: bool) -> bool {
    if w.len() > 4 || !w.chars().all(|c| c.is_ascii_alphanumeric()) {
        return s.contains(w);
    }
    s.split(|c: char| !c.is_alphanumeric()).any(|t| if last { t.starts_with(w) } else { t == w || t.strip_suffix('s') == Some(w) })
}

/// British and American spellings as one, so "centred" finds "Centered" and "color"
/// finds "Colours".
fn one_spelling(s: &str) -> String {
    s.replace("centred", "centered").replace("centre", "center").replace("colour", "color")
}

pub(super) fn filtering() -> bool {
    FILTER.with_borrow(|f| !f.words.is_empty())
}

/// Whether what's looked for is in `text`, and it isn't counted as shown.
fn filter_hit(text: &str) -> bool {
    FILTER.with_borrow(|f| f.words.is_empty() || words_match(&f.words, &f.section, text))
}

/// Whether something described by `text` is shown. In a search it's counted, and set off
/// from what's above it, as the rows that would have gone between aren't there.
pub(super) fn filter_show(ui: &mut Ui, text: &str) -> bool {
    if !filtering() {
        return true;
    }
    if !filter_hit(text) {
        return false;
    }
    let first = FILTER.with_borrow_mut(|f| {
        f.in_section += 1;
        f.total += 1;
        f.in_section == 1
    });
    if !first {
        divider_line(ui);
    }
    true
}

/// A window narrower than this has Settings fill it, its categories a page of their own.
const SETTINGS_NARROW: f32 = 820.0;
/// The sheet's largest size, proportioned like Liner's sleek two-pane Settings window.
const SETTINGS_MAX: Vec2 = vec2(1060.0, 820.0);
const SETTINGS_NAV: f32 = 248.0;
const SETTINGS_HEAD: f32 = 76.0;
const SETTINGS_COLUMN: f32 = 700.0;
const SETTINGS_SEARCH_H: f32 = 34.0;
const SETTINGS_FOOTER_H: f32 = 64.0;

#[derive(Clone, Default)]
struct SettingsNavHistory {
    tabs: Vec<SettingsTab>,
    pos: usize,
}

#[allow(dead_code)]
fn sync_settings_history(ctx: &egui::Context, tab: SettingsTab) -> (bool, bool) {
    ctx.data_mut(|d| {
        let h = d.get_temp_mut_or_insert_with(egui::Id::unique("settings-mac-history"), || SettingsNavHistory {
            tabs: vec![tab],
            pos: 0,
        });
        if h.tabs.get(h.pos).copied() != Some(tab) {
            h.tabs.truncate(h.pos + 1);
            h.tabs.push(tab);
            h.pos = h.tabs.len() - 1;
        }
        (h.pos > 0, h.pos + 1 < h.tabs.len())
    })
}

#[allow(dead_code)]
fn step_settings_history(app: &mut App, ctx: &egui::Context, delta: isize) {
    let target = ctx.data_mut(|d| {
        let h = d.get_temp_mut_or_insert_with(egui::Id::unique("settings-mac-history"), || SettingsNavHistory {
            tabs: vec![app.settings_tab],
            pos: 0,
        });
        let next = (h.pos as isize + delta).clamp(0, h.tabs.len().saturating_sub(1) as isize) as usize;
        if next != h.pos {
            h.pos = next;
            h.tabs.get(next).copied()
        } else {
            None
        }
    });
    if let Some(tab) = target {
        app.settings_tab = tab;
        app.settings_query.clear();
        app.settings_page = true;
    }
}

/// Settings, as a macOS System Settings split sheet over the app: sidebar on the left,
/// header navigation + grouped content cards on the right.
pub(super) fn settings_sheet(app: &mut App, ctx: &egui::Context, region: Rect) {
    let e = theme::anim_spring_tier(ctx, "settings-sheet", if app.settings_open { 1.0 } else { 0.0 }, theme::SpringTier::Sheet).clamp(0.0, 1.0);
    if e <= 0.001 {
        // Opened again, a narrow window starts at the list of categories.
        app.settings_page = false;
        return;
    }
    let words: Vec<String> = app.settings_query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    FILTER.set(SettingsFilter { words, ..Default::default() });
    let was_in_settings = IN_SETTINGS.replace(true);
    let narrow = region.width() < SETTINGS_NARROW;
    // Clear of the window's own buttons, which stay over it.
    let top = if super::titlebar::custom() || cfg!(target_os = "macos") { 44.0 } else { 16.0 };
    let sheet = if narrow {
        region.with_min_y(region.top() + top)
    } else {
        let room = Rect::from_min_max(pos2(region.left() + 32.0, region.top() + top), pos2(region.right() - 32.0, region.bottom() - 20.0));
        Rect::from_center_size(room.center(), room.size().min(SETTINGS_MAX))
    };
    let sheet = sheet.translate(vec2(0.0, (1.0 - e) * 14.0));
    // Over the queue, when it floats over the page too.
    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("settings-sheet"));
    ctx.move_to_top(layer);
    ctx.layer_painter(layer).rect_filled(ctx.content_rect(), 0.0, theme::shade(0.45 * e));
    egui::Area::new(egui::Id::unique("settings-sheet")).order(egui::Order::Middle).fixed_pos(region.min).constrain(false).show(ctx, |ui| {
        ui.set_clip_rect(region);
        let scrim = ui.allocate_rect(region, Sense::click());
        super::titlebar::drag_area(ui, Rect::from_min_size(region.min, vec2(region.width(), top)), "settings-scrim");
        ui.multiply_opacity(e);
        let light = theme::light();
        let accent = app.accent_color();
        let outer_fill = if light { theme::tint_surface(Color32::from_rgb(238, 238, 241), accent, 0.03) } else { theme::tint_surface(LINER_BG, accent, 0.05) };
        let pane_fill = if light { theme::tint_surface(Color32::from_rgb(248, 248, 250), accent, 0.02) } else { theme::tint_surface(LINER_PANE, accent, 0.055) };
        let outer_rim = theme::tier2_border();
        let pane_rim = theme::tier2_border();
        // Perfect Corner: right pane inset = 8px, pane radius = 12px => outer sheet radius = 20px.
        let radius = if narrow {
            egui::CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 }
        } else {
            egui::CornerRadius::same(20)
        };
        let frame = egui::Frame::new()
            .fill(outer_fill)
            .stroke(egui::Stroke::new(1.0, outer_rim))
            .corner_radius(radius)
            .shadow(if narrow {
                egui::epaint::Shadow::NONE
            } else {
                egui::epaint::Shadow { offset: [0, 22], blur: 62, spread: 0, color: Color32::from_black_alpha(170) }
            });
        ui.painter().add(frame.paint(sheet));
        // Any frosted overlay/dialog drawn over Settings must re-sample the dark Settings
        // sheet rather than reusing the main page's blurred album art from earlier in the frame.
        crate::shader::invalidate_glass_frame();
        // Clicks on the sheet are its own.
        ui.interact(sheet, ui.scope_id().with("sheet"), Sense::click());
        if narrow {
            settings_header(app, ui, Rect::from_min_size(sheet.min, vec2(sheet.width(), SETTINGS_HEAD)), true);
            let below = sheet.with_min_y(sheet.top() + SETTINGS_HEAD);
            if app.settings_page && !filtering() {
                settings_body(app, ui, below);
            } else {
                let mut search = ui.new_child(egui::UiBuilder::new().max_rect(below.shrink2(vec2(14.0, 10.0))).layout(egui::Layout::top_down(egui::Align::Min)));
                settings_search(app, &mut search);
                let rest = below.with_min_y(search.min_rect().bottom() + 8.0);
                if filtering() {
                    settings_body(app, ui, rest);
                } else {
                    let nav_h = (rest.height() - SETTINGS_FOOTER_H - 8.0).max(80.0);
                    let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(rest.min, vec2(rest.width(), nav_h)).shrink2(vec2(10.0, 0.0))).layout(egui::Layout::top_down(egui::Align::Min)));
                    settings_nav(app, &mut nav_ui, true);
                    let foot_r = Rect::from_min_max(pos2(rest.left() + 10.0, rest.bottom() - SETTINGS_FOOTER_H), pos2(rest.right() - 10.0, rest.bottom() - 8.0));
                    let mut foot_ui = ui.new_child(egui::UiBuilder::new().max_rect(foot_r).layout(egui::Layout::top_down(egui::Align::Min)));
                    settings_account_card(app, &mut foot_ui);
                }
            }
        } else {
            let nav = sheet.with_max_x(sheet.left() + SETTINGS_NAV);
            // Left obsidian sidebar: top search, scrollable grouped nav, pinned user footer card at bottom.
            let search_rect = Rect::from_min_size(pos2(nav.left() + 12.0, nav.top() + 14.0), vec2(nav.width() - 24.0, SETTINGS_SEARCH_H));
            let mut search_ui = ui.new_child(egui::UiBuilder::new().max_rect(search_rect).layout(egui::Layout::top_down(egui::Align::Min)));
            settings_search(app, &mut search_ui);

            let foot_rect = Rect::from_min_max(
                pos2(nav.left() + 10.0, nav.bottom() - SETTINGS_FOOTER_H - 4.0),
                pos2(nav.right() - 10.0, nav.bottom() - 10.0),
            );
            let nav_list_rect = Rect::from_min_max(
                pos2(nav.left() + 10.0, search_rect.bottom() + 8.0),
                pos2(nav.right() - 10.0, foot_rect.top() - 8.0),
            );
            let mut side = ui.new_child(egui::UiBuilder::new().max_rect(nav_list_rect).layout(egui::Layout::top_down(egui::Align::Min)));
            side.set_clip_rect(nav_list_rect.intersect(ui.clip_rect()));
            settings_nav(app, &mut side, false);

            let mut foot = ui.new_child(egui::UiBuilder::new().max_rect(foot_rect).layout(egui::Layout::top_down(egui::Align::Min)));
            foot.set_clip_rect(foot_rect.intersect(ui.clip_rect()));
            settings_account_card(app, &mut foot);

            // Right floating matte-charcoal panel inset 8px from obsidian sheet edges (Liner layout).
            let main = Rect::from_min_max(
                pos2(nav.right() + 2.0, sheet.top() + 8.0),
                pos2(sheet.right() - 8.0, sheet.bottom() - 8.0),
            );
            ui.painter().rect_filled(main, 12.0, pane_fill);
            ui.painter().rect_stroke(main, 12.0, egui::Stroke::new(1.0, pane_rim), egui::StrokeKind::Inside);
            settings_header(app, ui, Rect::from_min_size(main.min, vec2(main.width(), SETTINGS_HEAD)), false);
            settings_body(app, ui, main.with_min_y(main.top() + SETTINGS_HEAD));
        }
        if scrim.clicked() {
            app.settings_open = false;
        }
    });
    IN_SETTINGS.set(was_in_settings);
    FILTER.take();
}

/// Liner-style right-pane header: bold category title + muted summary subtitle on the left,
/// dark rounded-square Close `×` button (and optional Restart pill) on the right.
fn settings_header(app: &mut App, ui: &mut Ui, rect: Rect, narrow: bool) {
    let pad_x = if narrow { 16.0 } else { 28.0 };
    let inner = Rect::from_min_max(
        pos2(rect.left() + pad_x, rect.top() + 14.0),
        pos2(rect.right() - if narrow { 14.0 } else { 20.0 }, rect.bottom() - 4.0),
    );
    let page = if filtering() { tr!("settings-search-results") } else { app.settings_tab.label() };
    let subtitle = if filtering() { None } else { Some(app.settings_tab.summary(app)) };
    let light = theme::light();

    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Min)));
    if narrow && app.settings_page && !filtering() {
        if widgets::icon_button(&mut row, icon::CHEVRON_LEFT, 18.0, crate::tr!("nav-back"), false).clicked() {
            app.settings_page = false;
        }
        row.add_space(6.0);
    }
    let title_text = if narrow && !app.settings_page && !filtering() { tr!("settings-title") } else { page };
    let title_room = (inner.width() - 120.0).max(160.0);
    row.vertical(|ui| {
        ui.set_max_width(title_room);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(title_text).font(theme::bold(20.0)).color(theme::text()));
        if let Some(sub) = subtitle.filter(|_| !narrow || app.settings_page) {
            let sub_col = if light { Color32::from_black_alpha(140) } else { Color32::from_white_alpha(122) };
            let g = widgets::galley_based(ui, sub, theme::regular(13.0), sub_col, title_room, widgets::ui_base());
            ui.label(g);
        }
    });

    row.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        let (close_r, close_resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
        let close_resp = widgets::named(close_resp, crate::tr!("ui-close")).on_hover_cursor(egui::CursorIcon::PointingHand);
        let ch = theme::anim_bool(ui.ctx(), close_resp.id.with("h"), close_resp.hovered(), 0.12);
        let cbg = if light {
            Color32::from_black_alpha((14.0 + 16.0 * ch) as u8)
        } else {
            theme::lerp_color(LINER_NAV_ACTIVE, LINER_CONTROL_HOVER, ch)
        };
        let crim = if light { Color32::from_black_alpha(22) } else { Color32::from_white_alpha(22) };
        ui.painter().rect_filled(close_r, 8.0, cbg);
        ui.painter().rect_stroke(close_r, 8.0, egui::Stroke::new(1.0, crim), egui::StrokeKind::Inside);
        widgets::icon_at(ui, close_r.center(), icon::X, 14.5, theme::lerp_color(theme::text_dim(), theme::text(), ch));
        if close_resp.clicked() {
            app.settings_open = false;
        }
        let why = restart_reasons(app);
        if !why.is_empty() {
            ui.add_space(10.0);
            if pill(ui, tr!("settings-restart-to-apply"), None, true).on_hover_text(why.join("\n\n")).clicked() {
                app.restart(ui.ctx());
            }
        }
    });
}

/// What's been changed that only takes effect from the next start, as each one says it.
fn restart_reasons(app: &App) -> Vec<&'static str> {
    use super::mini;
    use crate::renderer::{self, Renderer};
    let dir = app.backend.data_dir();
    let opengl = renderer::active() == Renderer::OpenGl;
    let mut why = Vec::new();
    if crate::i18n::resolve(app.language.as_deref()) != crate::i18n::current() {
        why.push(tr!("settings-language-restart-desc"));
    }
    // A Wayland window can only be minimized, and can't bring itself back: from the next
    // start the app opens an X11 window instead while this is on.
    if app.close_to_tray && crate::wayland_window() {
        why.push(tr!("settings-close-to-tray-restart-desc"));
    }
    if cfg!(target_os = "linux") && super::titlebar::Choice::load(dir).own_here() != super::titlebar::custom() && std::env::var_os("YTM_NATIVE_TITLEBAR").is_none() {
        why.push(tr!("settings-title-bar-restart-desc"));
    }
    if app.wgpu_renderer != (renderer::active() == Renderer::Wgpu) {
        why.push(tr!("settings-renderer-restart-desc"));
    }
    #[cfg(windows)]
    if app.disable_rtss != crate::rtss::active() {
        why.push(tr!("settings-rtss-restart-desc"));
    }
    // The window type follows from the next start (Close to tray's covers it on).
    if crate::wayland_session() && app.mini_x11 == crate::wayland_window() && !app.close_to_tray {
        why.push(tr!("settings-keep-on-top-wayland-restart-desc"));
    }
    if opengl && mini::pill_saved(dir) != mini::pill_active() {
        why.push(tr!("settings-pill-mini-player-restart-desc"));
    }
    if opengl && crate::backdrop::supported() && crate::backdrop::load(dir) != crate::backdrop::active() {
        why.push(tr!("settings-window-material-restart-desc"));
    }
    if app.proxy_saved != *crate::proxy::active() {
        why.push(tr!("settings-proxy-restart-desc"));
    }
    why
}

/// The settings on show, in a column down the middle of `rect`; in a search, every one
/// that matches.
fn settings_body(app: &mut App, ui: &mut Ui, rect: Rect) {
    let mut area = egui::ScrollArea::vertical().id_salt(("settings", if filtering() { None } else { Some(app.settings_tab.label()) })).auto_shrink(false);
    // Dev hook: YTM_SCROLL=<px> pins the page scroll, for screenshots of lower sections.
    if let Some(y) = super::dev_var("YTM_SCROLL").and_then(|v| v.parse::<f32>().ok()) {
        area = area.vertical_scroll_offset(y);
    }
    let mut column = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    column.set_clip_rect(rect.intersect(ui.clip_rect()));
    area.show_viewport(&mut column, |ui, viewport| {
        let w = ui.available_width();
        let pad = if w < 640.0 { 16 } else { 28 };
        let col = (w - f32::from(pad) * 2.0).clamp(0.0, SETTINGS_COLUMN.max(w - f32::from(pad) * 2.0));
        egui::Frame::new().inner_margin(egui::Margin { left: pad, right: pad, top: 0, bottom: 0 }).show(ui, |ui| {
            ui.set_width(col);
            if filtering() {
                for tab in SettingsTab::ALL {
                    FILTER.with_borrow_mut(|f| f.tab = tab.label());
                    settings_tab(app, ui, tab);
                }
                if FILTER.with_borrow(|f| f.total == 0) {
                    // In the middle of the column, as the other empty pages, not a line in its corner.
                    ui.add_space(96.0);
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                        widgets::icon_at(ui, r.center(), icon::SEARCH, 32.0, theme::text_faint());
                        ui.add_space(14.0);
                        ui.label(RichText::new(tr!("settings-no-match", query = app.settings_query.trim())).font(theme::semibold(16.0)).color(theme::text_dim()));
                    });
                }
            } else {
                FILTER.with_borrow_mut(|f| f.tab = app.settings_tab.label());
                settings_hero(app, ui, app.settings_tab);
                settings_tab(app, ui, app.settings_tab);
            }
            ui.add_space(32.0);
        });
        // A search's results follow what's typed.
        if !filtering() {
            // The space the room's own spacing takes counts too: a short page doesn't scroll.
            let h = ui.min_rect().height() + ui.spacing().item_spacing.y;
            let room = settle_room(ui.ctx(), viewport.bottom() - h, (viewport.height() - h).max(0.0), h);
            if room > 0.0 {
                ui.add_space(room);
            }
        }
    });
}

/// Empty room under the settings, `h` tall now, when a section folds away (Discord's,
/// switched off) while scrolled down: while the page shrinks, all the room it takes to
/// stay where it's scrolled to (`needed`), so the section folds up under the pointer
/// rather than pull the page down; then less and less, so the page glides to its end.
/// `fill`: what only fills out a page shorter than the window, which moves nothing, so
/// it isn't part of the glide.
fn settle_room(ctx: &egui::Context, needed: f32, fill: f32, h: f32) -> f32 {
    #[derive(Clone, Copy, Default)]
    struct Settle {
        h: f32,
        /// The room that keeps the page where it was, past `fill`.
        scroll: f32,
        since: f64,
    }
    const SECS: f64 = 0.45;
    let id = egui::Id::unique("settings-settle");
    let now = ctx.input(|i| i.time);
    let mut s = ctx.data(|d| d.get_temp::<Settle>(id)).unwrap_or_default();
    let needed = needed.max(0.0);
    if h < s.h - 0.5 {
        s.scroll = (needed - fill).max(0.0);
        s.since = now;
    }
    s.h = h;
    ctx.data_mut(|d| d.insert_temp(id, s));
    let t = ((now - s.since) / theme::secs(SECS)) as f32;
    // Scrolling back up meanwhile gives it back sooner.
    let room = (fill + s.scroll * (1.0 - theme::ease_in_out(t.clamp(0.0, 1.0)))).min(needed);
    if t < 1.0 && s.scroll > 0.0 {
        ctx.request_repaint();
    }
    room
}

/// Picking a category ends a search: it's where you were looking to go.
fn settings_open(app: &mut App, tab: SettingsTab) {
    app.settings_tab = tab;
    app.settings_query.clear();
    app.settings_page = true;
}

fn settings_tab(app: &mut App, ui: &mut Ui, tab: SettingsTab) {
    match tab {
        SettingsTab::Account => settings_account(app, ui),
        SettingsTab::YouTube => settings_youtube(app, ui),
        SettingsTab::Appearance => settings_appearance(app, ui),
        SettingsTab::Mini => settings_mini(app, ui),
        SettingsTab::Playback => {
            settings_playback(app, ui);
            settings_tempo(app, ui);
            settings_videos(app, ui);
            settings_content(app, ui);
        }
        SettingsTab::Sound => {
            settings_sound(app, ui);
            settings_equalizer(app, ui);
        }
        SettingsTab::Lyrics => settings_lyrics(app, ui),
        SettingsTab::General => {
            settings_language_and_region(app, ui);
            settings_window(app, ui);
            if !app.hidden_home.is_empty() {
                settings_home(app, ui);
            }
            settings_downloads(app, ui);
            settings_storage(app, ui);
            settings_section(ui, tr!("settings-network"), None, None, |ui| network(app, ui));
            settings_advanced(app, ui);
        }
        SettingsTab::About => {
            settings_about(app, ui);
        }
    }
}

/// Liner-style bottom-left pinned user profile card (rounded-square avatar + emerald online dot +
/// display name + handle + right-side sign-out / open icon).
fn settings_account_card(app: &mut App, ui: &mut Ui) {
    let selected = !filtering() && app.settings_tab == SettingsTab::Account;
    let light = theme::light();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    let name = if app.logged_in {
        app.account_name.clone().unwrap_or_else(|| "Muziz".to_owned())
    } else {
        tr!("settings-not-signed-in").to_owned()
    };
    let sub = if app.logged_in {
        app.channels
            .as_ref()
            .and_then(|c| c.list.iter().find(|l| l.page_id == c.current).and_then(|l| l.handle.as_deref()))
            .unwrap_or(tr!("settings-account"))
    } else {
        tr!("nav-sign-in")
    };
    let resp = named(resp, &name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let accent = app.accent_color();
    let card_bg = if light {
        theme::tint_surface(Color32::from_rgb(248, 248, 250), accent, 0.03)
    } else if selected {
        theme::tint_surface(theme::lerp_color(LINER_PANE, LINER_NAV_ACTIVE, 0.65), accent, 0.08)
    } else {
        theme::tint_surface(theme::lerp_color(LINER_PANE, LINER_NAV_ACTIVE, 0.35 * h), accent, 0.06)
    };
    let rim = theme::tier2_border();
    // Perfect Corner: avatar radius 8px + 8px padding = 16px outer card radius.
    ui.painter().rect_filled(rect, 16.0, card_bg);
    ui.painter().rect_stroke(rect, 16.0, egui::Stroke::new(1.0, rim), egui::StrokeKind::Inside);

    let av_r = Rect::from_center_size(pos2(rect.left() + 25.0, rect.center().y), Vec2::splat(34.0));
    paint_settings_avatar(app, ui, av_r, 8.0, card_bg);

    // Optional right-side quick sign-out button when logged in (matches Liner's footer action icon).
    let mut sign_out_clicked = false;
    let right_pad = if app.logged_in {
        let btn_r = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), Vec2::splat(26.0));
        let btn_resp = named(ui.interact(btn_r, resp.id.with("logout"), Sense::click()), tr!("settings-sign-out"))
            .on_hover_text(tr!("settings-sign-out"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let bh = theme::anim_bool(ui.ctx(), btn_resp.id.with("h"), btn_resp.hovered(), 0.12);
        if bh > 0.01 {
            ui.painter().rect_filled(btn_r, 7.0, Color32::from_white_alpha((18.0 * bh) as u8));
        }
        widgets::icon_at(ui, btn_r.center(), icon::LOG_OUT, 14.0, theme::lerp_color(theme::text_dim(), theme::text(), bh));
        if btn_resp.clicked() {
            sign_out_clicked = true;
        }
        38.0
    } else {
        10.0
    };

    let tx = av_r.right() + 10.0;
    let room = (rect.right() - tx - right_pad).max(20.0);
    widgets::text_at(ui, pos2(tx, rect.center().y - 15.0), &name, theme::semibold(13.0), theme::text(), room);
    widgets::text_at(ui, pos2(tx, rect.center().y + 1.0), sub, theme::regular(11.5), theme::text_dim(), room);

    if sign_out_clicked {
        app.backend.request(crate::backend::Req::Logout);
    } else if resp.clicked() {
        settings_open(app, SettingsTab::Account);
    }
}

/// Rounded-square Liner avatar with emerald-green active presence dot at bottom-right.
fn paint_settings_avatar(app: &App, ui: &Ui, rect: Rect, radius: f32, cut_bg: Color32) {
    let initial = app.account_name.as_deref().and_then(|n| n.chars().next()).unwrap_or('Y');
    let tile_bg = if theme::light() { Color32::from_rgb(224, 224, 230) } else { Color32::from_rgb(30, 30, 34) };
    ui.painter().rect_filled(rect, radius, tile_bg);
    if app.logged_in {
        if let Some(avatar) = &app.account_avatar {
            widgets::paint_remote(ui, avatar, rect, radius, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, theme::semibold((rect.height() * 0.46).round()), theme::text());
        }
        let dot_r = (rect.height() * 0.135).clamp(4.0, 6.0);
        let dot_c = pos2(rect.right() - dot_r * 0.5, rect.bottom() - dot_r * 0.5);
        ui.painter().circle_filled(dot_c, dot_r + 1.8, cut_bg);
        ui.painter().circle_filled(dot_c, dot_r, LINER_ONLINE);
    } else {
        widgets::icon_at(ui, rect.center(), icon::USER, (rect.height() * 0.48).round(), theme::text_dim());
    }
}

/// Liner-style left-aligned profile banner on the Account tab (large rounded-square avatar + green dot
/// + bold display name + `@handle · YouTube Music`). Other tabs rely directly on the clean header.
fn settings_hero(app: &App, ui: &mut Ui, tab: SettingsTab) {
    if tab != SettingsTab::Account {
        return;
    }
    let light = theme::light();
    let pane_bg = if light { Color32::from_rgb(248, 248, 250) } else { LINER_PANE };
    ui.add_space(6.0);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let av_r = Rect::from_min_size(pos2(row.left(), row.center().y - 28.0), Vec2::splat(56.0));
    paint_settings_avatar(app, ui, av_r, 12.0, pane_bg);
    let tx = av_r.right() + 16.0;
    let room = (row.right() - tx).max(80.0);
    let name = if app.logged_in {
        app.account_name.clone().unwrap_or_else(|| "Muziz".to_owned())
    } else {
        tr!("settings-not-signed-in").to_owned()
    };
    let handle = app
        .channels
        .as_ref()
        .and_then(|c| c.list.iter().find(|l| l.page_id == c.current).and_then(|l| l.handle.as_deref()));
    let sub = if app.logged_in {
        match handle {
            Some(h) => format!("{h} · Muziz"),
            None => "Muziz".to_owned(),
        }
    } else {
        tr!("settings-not-signed-in-desc").to_owned()
    };
    widgets::text_at(ui, pos2(tx, row.center().y - 24.0), &name, theme::bold(21.0), theme::text(), room);
    widgets::text_at(ui, pos2(tx, row.center().y + 5.0), &sub, theme::regular(13.0), theme::text_dim(), room);
    ui.add_space(6.0);
}

/// Liner-style sidebar categories grouped under muted headings with crisp monochrome icons.
/// Active focus background is hard-pinned inside each selected row (no spring chase or bounce on scroll).
fn settings_nav(app: &mut App, ui: &mut Ui, chevrons: bool) {
    let mut pick = None;
    let light = theme::light();
    let group_col = if light { Color32::from_black_alpha(120) } else { Color32::from_white_alpha(104) };
    egui::ScrollArea::vertical().id_salt("settings-nav").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, (group, tabs)) in SettingsTab::groups().into_iter().enumerate() {
            ui.add_space(if i == 0 { 4.0 } else { 14.0 });
            let (hdr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            ui.painter().text(pos2(hdr.left() + 10.0, hdr.center().y), Align2::LEFT_CENTER, group, theme::semibold(11.5), group_col);
            ui.add_space(2.0);
            for &tab in tabs {
                let selected = !chevrons && !filtering() && tab == app.settings_tab;
                let resp = settings_nav_row(ui, tab, selected, chevrons);
                if resp.clicked() {
                    pick = Some(tab);
                }
            }
        }
        ui.add_space(10.0);
    });
    if let Some(t) = pick {
        settings_open(app, t);
    }
}

fn settings_nav_row(ui: &mut Ui, tab: SettingsTab, selected: bool, chevron: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if chevron { 42.0 } else { 34.0 }), Sense::click());
    let resp = named(resp, tab.label()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let room = rect.width() - 42.0 - if chevron { 28.0 } else { 10.0 };
    let font = if selected { theme::semibold(13.5) } else { theme::regular(13.5) };
    let text = widgets::galley_based(ui, tab.label(), font, Color32::PLACEHOLDER, room, widgets::ui_base());
    let resp = if widgets::is_elided(&text, tab.label()) { resp.on_hover_text(tab.label()) } else { resp };
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let light = theme::light();
    let (active_fill, active_rim, active_fg) = theme::active_tab_colors(ui.ctx());
    if selected {
        ui.painter().rect_filled(rect, 9.0, active_fill);
        ui.painter().rect_stroke(rect, 9.0, egui::Stroke::new(1.0, active_rim), egui::StrokeKind::Inside);
    } else if h > 0.01 {
        let hover_bg = if light { Color32::from_black_alpha((12.0 * h) as u8) } else { theme::with_alpha(LINER_NAV_HOVER, h) };
        ui.painter().rect_filled(rect, 9.0, hover_bg);
    }
    let muted_fg = if light { Color32::from_rgb(90, 90, 96) } else { Color32::from_rgb(174, 174, 180) };
    let icon_muted = if light { Color32::from_rgb(104, 104, 110) } else { Color32::from_rgb(154, 154, 160) };
    let fg = if selected { active_fg } else { theme::lerp_color(muted_fg, theme::text(), 0.55 * h) };
    let icon_fg = if selected { active_fg } else { theme::lerp_color(icon_muted, theme::text(), 0.55 * h) };
    tab.paint_icon(ui, pos2(rect.left() + 18.0, rect.center().y), 15.0, icon_fg, selected);
    ui.painter().galley(pos2(rect.left() + 38.0, rect.center().y - text.size().y / 2.0), text, fg);
    if chevron {
        widgets::icon_at(ui, pos2(rect.right() - 14.0, rect.center().y), icon::CHEVRON_RIGHT, 14.0, theme::text_faint());
    }
    resp
}

fn settings_search(app: &mut App, ui: &mut Ui) {
    let (rect, field) = ui.allocate_exact_size(vec2(ui.available_width(), SETTINGS_SEARCH_H), Sense::click());
    let field = field.on_hover_cursor(egui::CursorIcon::Text);
    let light = theme::light();
    let bg = if light { Color32::from_black_alpha(14) } else { LINER_SEARCH };
    let rim = if light { Color32::from_black_alpha(20) } else { Color32::from_white_alpha(20) };
    ui.painter().rect_filled(rect, 10.0, bg);
    ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(1.0, rim), egui::StrokeKind::Inside);
    widgets::icon_at(ui, pos2(rect.left() + 15.0, rect.center().y), icon::SEARCH, 13.5, theme::text_dim());
    let clearable = !app.settings_query.is_empty();
    let end = rect.right() - if clearable { 30.0 } else { 10.0 };
    let inner = Rect::from_min_max(pos2(rect.left() + 29.0, rect.top() + 2.0), pos2(end, rect.bottom() - 2.0));
    let hint = tr!("settings-search-box");
    let edit = ui.put(
        inner,
        egui::TextEdit::singleline(&mut app.settings_query)
            .id(egui::Id::unique("settings-search"))
            .hint_text(widgets::ui_text(hint, egui::TextStyle::Body.resolve(ui.style()), theme::text_faint()))
            .font(theme::regular(13.0))
            .frame(egui::Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .desired_width(inner.width()),
    ).accessible_name(hint);
    if clearable {
        let x = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), Vec2::splat(22.0));
        let resp = named(ui.interact(x, ui.scope_id().with("settings-clear"), Sense::click()), tr!("settings-clear")).on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
        if h > 0.0 {
            ui.painter().circle_filled(x.center(), 10.0, theme::glass(0.12 * h));
        }
        widgets::icon_at(ui, x.center(), icon::X, 12.0, theme::lerp_color(theme::text_dim(), theme::text(), h));
        if resp.clicked() {
            app.settings_query.clear();
            edit.request_focus();
        }
    }
    if field.clicked() || (!ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Slash))) {
        edit.request_focus();
    }
    // Esc takes the focus from a text box: it clears this one too.
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.settings_query.clear();
    }
}


/// Liner-style row with a rounded-square monochrome icon badge on the left, title + muted subtitle
/// in the middle, and right-aligned control (toggle, pill button, or status text).
fn liner_icon_row(
    ui: &mut Ui,
    glyph: Option<char>,
    badge_text: Option<&str>,
    title: &str,
    desc: Option<&str>,
    control_w: f32,
    control: impl FnOnce(&mut Ui),
) {
    if !filter_show(ui, &format!("{title} {}", desc.unwrap_or_default())) {
        return;
    }
    let w = ui.available_width();
    let badge_sz = 36.0;
    let gap = 14.0;
    let text_w = (w - badge_sz - gap - control_w - 16.0).max(160.0);
    let base = widgets::ui_base();
    let title_g = widgets::galley_based(ui, title, theme::semibold(13.5), theme::text(), text_w, base);
    let desc_g = desc.map(|d| widgets::galley_wrapped(ui, d, theme::regular(12.0), theme::text_dim(), text_w, 3));
    let text_h = title_g.size().y + desc_g.as_ref().map_or(0.0, |g| 3.0 + g.size().y);
    let row_h = text_h.max(badge_sz).max(40.0) + 12.0;

    let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
    let cy = rect.center().y;

    // Rounded-square Liner icon badge (#28282C in dark mode)
    let badge = Rect::from_min_size(pos2(rect.left(), cy - badge_sz * 0.5), Vec2::splat(badge_sz));
    let badge_bg = if theme::light() { Color32::from_rgb(232, 232, 238) } else { Color32::from_rgb(40, 40, 44) };
    let badge_rim = if theme::light() { Color32::from_black_alpha(16) } else { Color32::from_white_alpha(14) };
    ui.painter().rect_filled(badge, 10.0, badge_bg);
    ui.painter().rect_stroke(badge, 10.0, egui::Stroke::new(1.0, badge_rim), egui::StrokeKind::Inside);
    if let Some(ch) = glyph {
        widgets::icon_at(ui, badge.center(), ch, 16.0, theme::text_dim());
    } else if let Some(txt) = badge_text {
        ui.painter().text(badge.center(), Align2::CENTER_CENTER, txt, theme::bold(14.0), theme::text_dim());
    }

    // Title & description
    let tx = badge.right() + gap;
    let ty = cy - text_h * 0.5;
    ui.painter().galley(pos2(tx, ty), title_g.clone(), theme::text());
    if let Some(dg) = desc_g {
        ui.painter().galley(pos2(tx, ty + title_g.size().y + 3.0), dg, theme::text_dim());
    }

    // Right control area
    let ctrl_r = Rect::from_min_max(pos2(rect.right() - control_w, rect.top()), rect.max);
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(ctrl_r).layout(egui::Layout::right_to_left(egui::Align::Center)));
    control(&mut cui);
}

/// Settings › Account (Liner-inspired Sign-in & Devices layout + all existing Muziz account features).
fn settings_account(app: &mut App, ui: &mut Ui) {
    let busy = app.signing_in.load(Ordering::Relaxed);
    let (mut sign_in, mut sign_out) = (false, false);
    let now = ui.input(|i| i.time);
    if app.logged_in && app.channels_asked.is_none_or(|at| now - at > 60.0) {
        app.channels_asked = Some(now);
        app.backend.request(crate::backend::Req::Channels);
    }

    let handle = app
        .channels
        .as_ref()
        .and_then(|c| c.list.iter().find(|l| l.page_id == c.current).and_then(|l| l.handle.as_deref()))
        .map(str::to_owned);
    let account_label = app.account_name.clone().unwrap_or_else(|| "Muziz".to_owned());

    // 1. Sign-in card (matches Liner's Account › Sign-in card)
    settings_section(ui, "Đăng nhập", None, None, |ui| {
        if app.logged_in {
            let sub = handle
                .as_deref()
                .map(|h| format!("{h} · Đang hoạt động trong Muziz"))
                .unwrap_or_else(|| {
                    if cfg!(windows) { tr!("settings-signed-in-desc") } else { tr!("settings-signed-in-desc-system") }.to_owned()
                });
            liner_icon_row(ui, Some(icon::USER), None, &account_label, Some(&sub), 120.0, |ui| {
                ui.label(RichText::new("Đang bật").font(theme::semibold(12.5)).color(LINER_ONLINE));
            });

            if app.channels.as_ref().is_some_and(|c| c.list.len() > 1 || !c.list.iter().any(|l| l.page_id == c.current)) {
                divider(ui);
                liner_icon_row(ui, Some(icon::CIRCLE_USER), None, tr!("settings-channel"), Some(tr!("settings-channel-desc")), 230.0, |ui| {
                    channel_picker(app, ui);
                });
            }

            divider(ui);
            let google_sub = handle
                .as_deref()
                .map(|h| format!("{h} · Phương thức đăng nhập chính"))
                .unwrap_or_else(|| "Đã kết nối tài khoản Google".to_owned());
            let mut google_on = true;
            liner_icon_row(ui, None, Some("G"), "Google", Some(&google_sub), 90.0, |ui| {
                if toggle(ui, &mut google_on, "Google").changed() && !google_on {
                    sign_out = true;
                }
            });

            divider(ui);
            liner_icon_row(ui, Some(icon::MUSIC), None, "YouTube", Some("Quản lý phát nhạc và đồng bộ thư viện YouTube"), 120.0, |ui| {
                if pill(ui, "Cấu hình", None, false).clicked() {
                    settings_open(app, SettingsTab::YouTube);
                }
            });
        } else {
            liner_icon_row(ui, None, Some("G"), "Google", Some(tr!("settings-not-signed-in-desc")), 180.0, |ui| {
                if busy {
                    widgets::loader(ui);
                } else {
                    sign_in = pill(ui, tr!("settings-sign-in-with-google"), Some(icon::CIRCLE_USER), true).clicked();
                }
            });
            divider(ui);
            liner_icon_row(ui, Some(icon::LINK), None, tr!("settings-sign-in-with-cookies"), Some(tr!("settings-sign-in-with-cookies-desc")), 160.0, |ui| {
                if pill(ui, tr!("settings-paste-cookies"), None, false).clicked() {
                    app.cookie_import_open = !app.cookie_import_open;
                }
            });
            if app.cookie_import_open {
                ui.add_space(4.0);
                if super::account::cookie_paste_box(
                    ui,
                    &mut app.cookie_input,
                    tr!("settings-cookie-instructions"),
                    tr!("settings-cookie-hint"),
                    "https://www.youtube.com/",
                    busy,
                ) {
                    let cookie = super::account::normalize_cookie_header(&app.cookie_input);
                    if !cookie.is_empty() {
                        app.backend.request(crate::backend::Req::SetCookie(cookie));
                        app.cookie_input.clear();
                        app.cookie_import_open = false;
                    }
                }
            }
        }
    });

    // 2. Devices card (NEW from Liner Account tab)
    let ver = crate::update::display_version();
    let build = crate::update::build_number();
    let os_name = if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(windows) {
        "Windows"
    } else {
        "Linux"
    };
    let dev_title = format!("{os_name} · Muziz {ver}");
    let dev_desc = format!("Thiết bị này · Build {build}");
    settings_section(ui, "Thiết bị", None, None, |ui| {
        liner_icon_row(ui, Some(icon::MONITOR_SPEAKER), None, &dev_title, Some(&dev_desc), 100.0, |ui| {
            ui.label(RichText::new("Hiện tại").font(theme::regular(12.5)).color(theme::text_dim()));
        });
    });

    if app.logged_in && !filtering() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let btn = ui.add(
                egui::Button::new(RichText::new(tr!("settings-sign-out")).font(theme::semibold(13.5)).color(Color32::from_rgb(255, 69, 58)))
                    .frame(false),
            );
            if btn.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                sign_out = true;
            }
        });
    }

    if busy && !filtering() {
        ui.add_space(6.0);
        widgets::note(ui, tr!("settings-sign-in-finish"), theme::regular(12.5), theme::text_dim());
    }
    if sign_in {
        app.start_sign_in(ui.ctx());
    }
    if sign_out {
        app.settle_now();
        app.backend.request(crate::backend::Req::Logout);
    }
}

/// Settings › YouTube (NEW tab copied from Liner: playback auth, sign-in prompt, library sync & session).
fn settings_youtube(app: &mut App, ui: &mut Ui) {
    let busy = app.signing_in.load(Ordering::Relaxed);
    let (mut sign_in, mut sign_out) = (false, false);

    // Top YouTube status banner card (matches Liner Image 4)
    settings_section(ui, "", None, None, |ui| {
        if app.logged_in {
            let name = app.account_name.clone().unwrap_or_else(|| "YouTube".to_owned());
            liner_icon_row(ui, Some(icon::PLAY), None, &format!("Đã đăng nhập · {name}"), Some("Tài khoản YouTube đang hoạt động ổn định."), 140.0, |ui| {
                sign_out = pill(ui, tr!("settings-sign-out"), Some(icon::LOG_OUT), false).clicked();
            });
            if app.channels.as_ref().is_some_and(|c| c.list.len() > 1 || !c.list.iter().any(|l| l.page_id == c.current)) {
                divider(ui);
                liner_icon_row(ui, Some(icon::CIRCLE_USER), None, tr!("settings-channel"), Some(tr!("settings-channel-desc")), 230.0, |ui| {
                    channel_picker(app, ui);
                });
            }
        } else {
            liner_icon_row(ui, Some(icon::PLAY), None, "Chưa đăng nhập", Some("Đăng nhập để giữ phát nhạc YouTube hoạt động ổn định"), 140.0, |ui| {
                if busy {
                    widgets::loader(ui);
                } else {
                    sign_in = pill(ui, tr!("nav-sign-in"), None, true).clicked();
                }
            });
        }
    });

    // Playback card (Liner's 3 core YouTube toggles)
    settings_section(ui, "Phát nhạc", None, None, |ui| {
        liner_icon_row(
            ui,
            Some(icon::PLAY),
            None,
            "Phát qua tài khoản của bạn",
            Some("Yêu cầu luồng âm thanh YouTube bằng tài khoản đã đăng nhập để tránh bị chặn phát."),
            70.0,
            |ui| {
                toggle(ui, &mut app.yt_play_through_account, "Phát qua tài khoản của bạn");
            },
        );
        divider(ui);
        liner_icon_row(
            ui,
            Some(icon::CIRCLE_USER),
            None,
            "Hỏi đăng nhập khi bị chặn",
            Some("Hiển thị thông báo mời đăng nhập khi YouTube chặn phát thay vì tự bỏ qua bài hát."),
            70.0,
            |ui| {
                toggle(ui, &mut app.yt_ask_sign_in, "Hỏi đăng nhập khi bị chặn");
            },
        );
        divider(ui);
        liner_icon_row(
            ui,
            Some(icon::LIST_MUSIC),
            None,
            "Đồng bộ thư viện",
            Some("Hiển thị danh sách phát và album từ tài khoản YouTube trong Thư viện và thanh bên cạnh danh sách cục bộ."),
            70.0,
            |ui| {
                if toggle(ui, &mut app.yt_sync_library, "Đồng bộ thư viện").changed() && app.yt_sync_library && app.logged_in {
                    app.request_library();
                }
            },
        );
    });

    // Account card (Liner's bottom Account toggle + Muziz cookie fallback)
    settings_section(ui, "Tài khoản", None, None, |ui| {
        liner_icon_row(
            ui,
            Some(icon::LOG_OUT),
            None,
            "Đăng xuất cùng Muziz",
            Some("Tự động đăng xuất phiên YouTube khi bạn đăng xuất tài khoản Muziz."),
            70.0,
            |ui| {
                toggle(ui, &mut app.yt_sign_out_with_app, "Đăng xuất cùng Muziz");
            },
        );
        if !app.logged_in {
            divider(ui);
            liner_icon_row(ui, Some(icon::LINK), None, tr!("settings-sign-in-with-cookies"), Some(tr!("settings-sign-in-with-cookies-desc")), 160.0, |ui| {
                if pill(ui, tr!("settings-paste-cookies"), None, false).clicked() {
                    app.cookie_import_open = !app.cookie_import_open;
                }
            });
        }
    });

    if sign_in {
        app.start_sign_in(ui.ctx());
    }
    if sign_out {
        app.settle_now();
        app.backend.request(crate::backend::Req::Logout);
    }
}

fn channel_picker(app: &mut App, ui: &mut Ui) {
    let Some(crate::backend::Channels { list, current, epoch }) = &app.channels else { return };
    // A brand channel often has the account's name: the handle, or "No channel" (as
    // YouTube's switcher says), tells them apart.
    let label = |c: &crate::ytm::Channel| match (&c.handle, c.has_channel) {
        (Some(h), _) => format!("{} ({h})", c.name),
        (None, false) => tr!("settings-no-channel", name = c.name.as_str()),
        (None, true) => c.name.clone(),
    };
    // The button is narrower: a handle alone is enough there.
    let shown = match list.iter().find(|c| c.page_id == *current) {
        Some(c) => c.handle.clone().unwrap_or_else(|| label(c)),
        None => tr!("settings-another-channel").to_owned(),
    };
    // A transfer would go on as the new channel.
    if app.transfer.running() {
        widgets::note(ui, tr!("settings-channel-not-during-transfer"), theme::regular(13.0), theme::text_dim());
        return;
    }
    let switching = app.switching_to.is_some();
    let btn = dropdown_button(ui, if switching { tr!("settings-switching") } else { &shown }, 220.0, tr!("settings-channel"));
    let mut pick = None;
    widgets::menu_popup(&btn).show(|ui| {
        widgets::menu_body(ui, 300.0);
        dropdown_list(ui, 320.0, |ui| {
            for c in list {
                if option_row(ui, &label(c), c.page_id == *current).clicked() {
                    pick = Some(c.clone());
                    ui.close();
                }
            }
        });
    });
    if let Some(c) = pick.filter(|c| c.page_id != *current && !switching) {
        app.switching_to = Some(label(&c));
        let epoch = *epoch;
        app.settle_now();
        app.backend.request(crate::backend::Req::SwitchChannel { page_id: c.page_id, epoch });
    }
}

/// Settings › Playback (streamlined core playback controls).
fn settings_playback(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-playback"), None, None, |ui| {
        setting_row(ui, tr!("settings-autoplay"), Some(tr!("settings-autoplay-desc")), |ui| {
            toggle(ui, &mut app.autoplay, tr!("settings-autoplay"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-pick-up-queue"), Some(tr!("settings-pick-up-queue-desc")), |ui| {
            toggle(ui, &mut app.pick_up_queue, tr!("settings-pick-up-queue"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-resume-on-open"), Some(tr!("settings-resume-on-open-desc")), |ui| {
            toggle(ui, &mut app.resume_on_open, tr!("settings-resume-on-open"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-smart-shuffle"), Some(tr!("settings-smart-shuffle-desc")), |ui| {
            if toggle(ui, &mut app.smart_shuffle, tr!("settings-smart-shuffle")).changed() {
                if app.smart_shuffle {
                    app.smart_mix();
                } else {
                    app.queue.drop_mixed();
                }
            }
        });
        divider(ui);
        // Off (and shown off) while crossfade is on: songs overlap rather than chaining end to end.
        ui.add_enabled_ui(!app.crossfade, |ui| {
            setting_row(ui, tr!("settings-gapless-playback"), Some(tr!("settings-gapless-playback-desc")), |ui| {
                let mut on = !app.crossfade && app.gapless;
                if toggle(ui, &mut on, tr!("settings-gapless-playback")).changed() {
                    app.gapless = on;
                    app.set_gapless();
                }
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-crossfade-songs"), Some(tr!("settings-crossfade-songs-desc")), |ui| {
            if toggle(ui, &mut app.crossfade, tr!("settings-crossfade-songs")).changed() {
                app.set_crossfade();
            }
        });
        if app.crossfade {
            divider(ui);
            setting_row_wide(ui, tr!("settings-crossfade-length"), None, SLIDER_W, |ui| {
                if seconds_slider(ui, &mut app.crossfade_secs, 1..=super::CROSSFADE_MAX, tr!("settings-crossfade-length")).changed() {
                    app.set_crossfade();
                }
            });
            divider(ui);
            let title = tr!("settings-crossfade-style");
            setting_row(ui, title, Some(tr!("settings-crossfade-style-desc")), |ui| {
                let btn = dropdown_button(ui, app.crossfade_style.label(), 160.0, title);
                widgets::menu_popup(&btn).show(|ui| {
                    widgets::menu_body(ui, 160.0);
                    for style in crate::audio::CrossfadeStyle::ALL {
                        if option_row(ui, style.label(), style == app.crossfade_style).clicked() {
                            app.crossfade_style = style;
                            app.audio.set_crossfade_style(style);
                            ui.close();
                        }
                    }
                });
            });
            divider(ui);
            setting_row(ui, tr!("settings-crossfade-when-skipping"), Some(tr!("settings-crossfade-when-skipping-desc")), |ui| {
                toggle(ui, &mut app.crossfade_skips, tr!("settings-crossfade-when-skipping"));
            });
        }
        divider(ui);
        setting_row(ui, tr!("settings-skip-silence"), Some(tr!("settings-skip-silence-desc")), |ui| {
            if toggle(ui, &mut app.skip_silence, tr!("settings-skip-silence")).changed() {
                app.audio.set_skip_silence(app.skip_silence);
            }
        });
    });
}

/// Settings › Playback › Content (streamlined essential filters).
fn settings_content(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-content"), None, None, |ui| {
        setting_row(ui, tr!("settings-hide-explicit-songs"), Some(tr!("settings-hide-explicit-songs-desc")), |ui| {
            if toggle(ui, &mut app.hide_explicit, tr!("settings-hide-explicit-songs")).changed() {
                app.set_hide_explicit();
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-ratings-skip-disliked"), Some(tr!("settings-ratings-skip-disliked-desc")), |ui| {
            toggle(ui, &mut app.rating_settings.skip_disliked, tr!("settings-ratings-skip-disliked"));
        });
    });
}

/// Settings › Sound (streamlined core audio & output controls).
fn settings_sound(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-sound"), None, None, |ui| {
        let desc = normalization_desc(app);
        setting_row(ui, tr!("settings-volume-normalization"), Some(&desc), |ui| {
            use crate::audio::Normalize;
            let btn = dropdown_button(ui, app.normalize.label(), 120.0, tr!("settings-volume-normalization"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 120.0);
                for level in Normalize::ALL {
                    if option_row(ui, level.label(), level == app.normalize).clicked() {
                        app.normalize = level;
                        app.audio.set_normalize(level);
                        ui.close();
                    }
                }
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-fade-when-pausing"), Some(tr!("settings-fade-when-pausing-desc")), |ui| {
            if toggle(ui, &mut app.pause_fade, tr!("settings-fade-when-pausing")).changed() {
                app.audio.set_pause_fade(app.pause_fade);
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-high-quality-audio"), Some(tr!("settings-high-quality-audio-desc")), |ui| {
            if toggle(ui, &mut app.high_quality, tr!("settings-high-quality-audio")).changed() {
                app.backend.set_high_quality(app.high_quality);
            }
        });
        divider(ui);
        stereo_settings(app, ui);
        divider(ui);
        let desc = if cfg!(windows) { tr!("settings-output-device-desc") } else { tr!("settings-output-device-desc-system") };
        setting_row(ui, tr!("settings-output-device"), Some(desc), |ui| {
            play_on_picker(app, ui);
        });
    });
}

/// Settings › Music videos.
fn settings_videos(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-music-videos"), None, None, |ui| {
        setting_row(ui, tr!("settings-songs-not-videos"), Some(tr!("settings-songs-not-videos-desc")), |ui| {
            toggle(ui, &mut app.play_songs, tr!("settings-songs-not-videos"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-show-music-videos"), Some(tr!("settings-show-music-videos-desc")), |ui| {
            let mut on = app.show_video;
            if toggle(ui, &mut on, tr!("settings-show-music-videos")).changed() {
                app.actions.push(Action::ToggleVideo);
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-video-quality"), Some(tr!("settings-video-quality-desc")), |ui| {
            let label = |h: u32| super::video_quality_label(h, None);
            let btn = dropdown_button(ui, &label(app.video_quality), 120.0, tr!("settings-video-quality"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 120.0);
                for h in super::VIDEO_QUALITIES {
                    if option_row(ui, &label(h), h == app.video_quality).clicked() {
                        super::nowplaying::set_video_quality(app, h);
                        ui.close();
                    }
                }
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-ambient-light"), Some(tr!("settings-ambient-light-desc")), |ui| {
            toggle(ui, &mut app.ambient_light, tr!("settings-ambient-light"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-animated-covers"), Some(tr!("settings-animated-covers-desc")), |ui| {
            toggle(ui, &mut app.animated_covers, tr!("settings-animated-covers"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-hide-videos-in-search"), Some(tr!("settings-hide-videos-in-search-desc")), |ui| {
            toggle(ui, &mut app.hide_search_videos, tr!("settings-hide-videos-in-search"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-skip-non-music-parts"), Some(tr!("settings-skip-non-music-parts-desc")), |ui| {
            if toggle(ui, &mut app.sponsorblock, tr!("settings-skip-non-music-parts")).changed() {
                app.request_segments();
            }
        });
    });
}

/// Settings › General › Downloads (streamlined core download preferences).
fn settings_downloads(_app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-downloads"), None, Some(tr!("settings-downloads-note")), |ui| {
        let folder = crate::downloads::folder().display().to_string();
        setting_row(ui, tr!("settings-download-folder"), Some(&folder), |ui| {
            if pill(ui, tr!("settings-change"), None, false).clicked() {
                crate::downloads::pick_folder(ui.ctx());
            }
            ui.add_space(6.0);
            if pill(ui, tr!("settings-open"), Some(icon::FOLDER_OPEN), false).clicked() {
                crate::downloads::open_folder();
            }
        });
        divider(ui);
        use crate::downloads::FileLyrics;
        let label = |m: FileLyrics| match m {
            FileLyrics::Synced => tr!("settings-file-lyrics-synced"),
            FileLyrics::Plain => tr!("settings-file-lyrics-plain"),
            FileLyrics::Off => tr!("settings-file-lyrics-off"),
        };
        let mut pick = None;
        setting_row(ui, tr!("settings-file-lyrics"), Some(tr!("settings-file-lyrics-desc")), |ui| {
            let now = crate::downloads::file_lyrics();
            let btn = dropdown_button(ui, label(now), 160.0, tr!("settings-file-lyrics"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 160.0);
                for m in FileLyrics::ALL {
                    if option_row(ui, label(m), m == now).clicked() {
                        pick = Some(m);
                        ui.close();
                    }
                }
            });
        });
        if let Some(m) = pick {
            crate::downloads::set_file_lyrics(m);
        }
        divider(ui);
        use crate::downloads::FileFormat;
        let label = |f: FileFormat| match f {
            FileFormat::Aac => tr!("settings-file-format-aac"),
            FileFormat::Opus => tr!("settings-file-format-opus"),
        };
        let now = crate::downloads::format();
        setting_row(ui, tr!("settings-file-format"), Some(tr!("settings-file-format-desc")), |ui| {
            let btn = dropdown_button(ui, label(now), 160.0, tr!("settings-file-format"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 160.0);
                for f in FileFormat::ALL {
                    if option_row(ui, label(f), f == now).clicked() {
                        crate::downloads::set_format(f);
                        ui.close();
                    }
                }
            });
        });
    });
}

/// Settings › Storage: how much room the cache takes, and clearing it.
fn settings_storage(app: &mut App, ui: &mut Ui) {
    if let Some(freed) = app.storage.take_freed() {
        app.toast(tr!("settings-cache-cleared", size = crate::cache::size_text(freed)));
    }
    let now = ui.input(|i| i.time);
    let size = app.storage.size(ui.ctx(), app.backend.data_dir(), now);
    let clearing = app.storage.clearing();
    settings_section(ui, tr!("settings-storage"), None, None, |ui| {
        let desc = match size {
            _ if clearing => tr!("settings-clearing").to_owned(),
            Some(n) => crate::cache::size_text(n),
            None => tr!("settings-measuring").to_owned(),
        };
        setting_row(ui, tr!("settings-cache"), Some(&desc), |ui| {
            let clear_btn = pill(ui, tr!("settings-clear-cache"), Some(icon::TRASH_2), false);
            if clear_btn.clicked() && !clearing {
                super::dissolve::stash_for_dialog(
                    ui.ctx(),
                    super::dissolve::DissolveSpec::row(clear_btn.rect, clear_btn.rect.height() * 0.5, tr!("settings-cache"), Some(desc.clone())),
                );
                app.dialog = Some(super::Dialog::ConfirmClearCache);
            }
        });
    });
}

/// Settings › Lyrics: the better-lyrics extension's options.
fn settings_lyrics(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-lyrics"), None, None, |ui| {
        setting_row(ui, tr!("settings-romanization"), Some(tr!("settings-romanization-desc")), |ui| {
            toggle(ui, &mut app.show_roman, tr!("settings-romanization"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-translation"), Some(tr!("settings-translation-desc")), |ui| {
            toggle(ui, &mut app.show_trans, tr!("settings-translation"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-translate-into"), None, |ui| {
            let current = crate::i18n::lyrics_name(&app.lyric_prefs.target);
            if let Some(Some(code)) = language_picker(ui, &current, tr!("settings-translate-into"), Some(&app.lyric_prefs.target), None, |lang| lang.lyrics) {
                app.lyric_prefs.target = code.to_owned();
            }
        });
        divider(ui);
        // Another theme's lyrics (Spicy's, Apple Music's, …) under this theme's pages.
        setting_row(ui, tr!("settings-lyrics-look"), Some(tr!("settings-lyrics-look-desc")), |ui| {
            let theme_default = tr!("settings-theme-default");
            let now = app.lyric_prefs.look.as_deref().map_or(theme_default, |id| crate::preset::get(id).name.as_str());
            let btn = dropdown_button(ui, now, 210.0, tr!("settings-lyrics-look"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 260.0);
                dropdown_list(ui, 320.0, |ui| {
                    let looks = std::iter::once(None).chain(crate::preset::all().iter().map(Some));
                    for p in looks {
                        let id = p.map(|p| p.id.clone());
                        let checked = id == app.lyric_prefs.look;
                        let row = option_row(ui, p.map_or(theme_default, |p| p.name.as_str()), checked);
                        if checked && btn.clicked() {
                            row.scroll_to_me(Some(egui::Align::Center));
                        }
                        if row.clicked() {
                            app.lyric_prefs.look = id;
                            ui.close();
                        }
                    }
                });
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-text-size"), Some(tr!("settings-text-size-desc")), |ui| {
            percent_stepper(ui, &mut app.lyric_prefs.text_scale, super::lyric_prefs::TEXT_SCALE, tr!("settings-larger"), tr!("settings-smaller"));
        });
        divider(ui);
        use crate::preset::Weight;
        let weight_name = |w: Option<Weight>| match w {
            None => tr!("settings-theme-default"),
            Some(Weight::Light) => tr!("settings-weight-light"),
            Some(Weight::Regular) => tr!("settings-weight-regular"),
            Some(Weight::Medium) => tr!("settings-weight-medium"),
            Some(Weight::Semibold) => tr!("settings-weight-semibold"),
            Some(Weight::Bold) => tr!("settings-weight-bold"),
            Some(Weight::ExtraBold) => tr!("settings-weight-extra-bold"),
        };
        setting_row(ui, tr!("settings-line-weight"), Some(tr!("settings-line-weight-desc")), |ui| {
            let now = app.lyric_prefs.weight;
            let btn = dropdown_button(ui, weight_name(now), 160.0, tr!("settings-line-weight"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 160.0);
                for w in std::iter::once(None).chain(Weight::ALL.map(Some)) {
                    if option_row(ui, weight_name(w), w == now).clicked() {
                        app.lyric_prefs.weight = w;
                        ui.close();
                    }
                }
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-translation-size"), Some(tr!("settings-translation-size-desc")), |ui| {
            percent_stepper(ui, &mut app.lyric_prefs.deco_scale, super::lyric_prefs::DECO_SCALE, tr!("settings-larger"), tr!("settings-smaller"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-quick-line-changes"), Some(tr!("settings-quick-line-changes-desc")), |ui| {
            toggle(ui, &mut app.quick_lyric_scroll, tr!("settings-quick-line-changes"));
        });
        #[cfg(target_os = "macos")]
        {
            divider(ui);
            setting_row(
                ui,
                "Tự động căn lời bằng AI",
                Some("Dùng Whisper AI cục bộ (tải 1 lần ~57 MB, tăng tốc Metal) tự động căn khớp karaoke cho các bài Live / Cover / Remix chưa có lời đồng bộ."),
                |ui| {
                    toggle(ui, &mut app.ai_align_auto, "Tự động căn lời bằng AI");
                },
            );
        }
    });
    settings_section(ui, tr!("settings-lyrics-timing"), None, None, |ui| {
        setting_row(ui, tr!("settings-timing-offset"), Some(tr!("settings-timing-offset-desc")), |ui| {
            let v = &mut app.lyric_prefs.global_offset;
            if ui.add(egui::Button::new("+").min_size(vec2(28.0, 26.0))).on_hover_text(tr!("settings-later")).clicked() {
                *v = ((*v + 0.1) * 10.0).round() / 10.0;
            }
            ui.label(egui::RichText::new(format!("{:+.1} s", *v).replace("+0.0", "0.0")).font(theme::semibold(13.0)));
            if ui.add(egui::Button::new("−").min_size(vec2(28.0, 26.0))).on_hover_text(tr!("settings-earlier")).clicked() {
                *v = ((*v - 0.1) * 10.0).round() / 10.0;
            }
        });
    });
    settings_section(ui, tr!("settings-lyrics-sources"), None, None, |ui| {
        // Source order: the first enabled source with lyrics for a song is shown; the
        // lyrics toolbar can pick another for that song.
        let names = app.lyric_prefs.order.iter().map(|(p, _)| p.name()).collect::<Vec<_>>().join(" ");
        if !filter_show(ui, &format!("{} {names}", tr!("settings-lyrics-sources-note"))) {
            return;
        }
        ui.add_space(12.0);
        widgets::note(ui, tr!("settings-lyrics-sources-note"), theme::regular(12.5), theme::text_dim());
        ui.add_space(8.0);
        let n = app.lyric_prefs.order.len();
        let mut swap: Option<(usize, usize)> = None;
        let mut changed = false;
        let mut netease_enabled = false;
        for (i, entry) in app.lyric_prefs.order.iter_mut().enumerate() {
            let (p, on) = *entry;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let mut enabled = on;
            let toggle = toggle(&mut row, &mut enabled, p.name());
            let toggle = if p.is_netease() {
                toggle.on_hover_text(tr!("settings-netease-source-desc"))
            } else {
                toggle
            };
            if toggle.changed() {
                entry.1 = enabled;
                changed = true;
                netease_enabled |= p.is_netease() && enabled;
            }
            row.add_space(10.0);
            let kind = match p.sync() {
                crate::lyrics::SyncKind::Syllable => "syllable",
                crate::lyrics::SyncKind::Word => "word",
                crate::lyrics::SyncKind::Line => "line",
                crate::lyrics::SyncKind::Unsynced => "plain",
            };
            row.label(egui::RichText::new(p.name()).font(theme::semibold(13.5)).color(if on { theme::text() } else { theme::text_dim() }));
            row.label(egui::RichText::new(kind).font(theme::regular(12.0)).color(theme::text_dim()));
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(i + 1 < n, egui::Button::new("↓").min_size(vec2(28.0, 24.0))).on_hover_text(tr!("settings-lower")).clicked() {
                    swap = Some((i, i + 1));
                }
                if ui.add_enabled(i > 0, egui::Button::new("↑").min_size(vec2(28.0, 24.0))).on_hover_text(tr!("settings-higher")).clicked() {
                    swap = Some((i, i - 1));
                }
            });
        }
        if let Some((a, b)) = swap {
            app.lyric_prefs.order.swap(a, b);
            changed = true;
        }
        // Downloaded files' lyrics follow the new order the next time each song plays.
        if changed {
            app.lyric_prefs.share();
        }
        if netease_enabled && let Some(track) = app.playing_as().or_else(|| app.current()).cloned() {
            app.backend.request(crate::backend::Req::Lyrics(track));
        }
        ui.add_space(6.0);
    });
}

/// A setting that's a multiple of the theme's own value: + and − by `step` within
/// `min..=max`, shown as a percentage (100%: the theme's).
fn percent_stepper(ui: &mut Ui, v: &mut f32, (min, max, step): (f32, f32, f32), more: &str, less: &str) {
    // In hundredths, so steps land on exact values and 100% is exactly the theme's.
    let snap = |x: f32| (x * 100.0).round() / 100.0;
    if ui.add_enabled(*v < max - 0.001, egui::Button::new("+").min_size(vec2(28.0, 26.0))).on_hover_text(more).clicked() {
        *v = snap(*v + step).min(max);
    }
    ui.label(egui::RichText::new(format!("{:.0}%", *v * 100.0)).font(theme::semibold(13.0)));
    if ui.add_enabled(*v > min + 0.001, egui::Button::new("−").min_size(vec2(28.0, 26.0))).on_hover_text(less).clicked() {
        *v = snap(*v - step).max(min);
    }
}

/// Settings › Themes (retained internally; theme is locked to `dynamic-background`).
#[allow(dead_code)]
fn settings_themes(app: &mut App, ui: &mut Ui) {
    let was_theme = app.theme_id.clone();
    settings_section(ui, tr!("settings-colours"), None, None, |ui| {
        let desc = if cfg!(windows) {
            tr!("settings-mode-desc-windows")
        } else {
            tr!("settings-mode-desc")
        };
        let mut pick = None;
        setting_row(ui, tr!("settings-mode"), Some(desc), |ui| {
            let btn = dropdown_button(ui, app.appearance.label(), 160.0, tr!("settings-mode"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 160.0);
                for a in theme::Appearance::ALL {
                    if option_row(ui, a.label(), a == app.appearance).clicked() {
                        pick = Some(a);
                        ui.close();
                    }
                }
            });
        });
        if let Some(a) = pick {
            app.appearance = a;
        }
        divider(ui);
        {
            use super::AccentSource;
            // System is offered where there's a system accent to follow (Windows).
            let has_system = theme::system_accent().is_some();
            let desc = if app.accent_source == AccentSource::File {
                tr!("settings-accent-desc-file").to_owned()
            } else if has_system {
                tr!("settings-accent-desc-windows").to_owned()
            } else {
                tr!("settings-accent-desc").to_owned()
            };
            setting_row(ui, tr!("settings-accent-colour"), Some(&desc), |ui| {
                let btn = dropdown_button(ui, app.accent_source.label(), 120.0, tr!("settings-accent-colour"));
                let mut pick = None;
                widgets::menu_popup(&btn).show(|ui| {
                    widgets::menu_body(ui, 120.0);
                    let current = app.accent_source;
                    // Custom starts from the colour showing now (before light pages deepen
                    // it, or it would be deepened twice).
                    let options = [AccentSource::Theme, AccentSource::System, AccentSource::File, AccentSource::Custom(app.base_accent())];
                    for o in options.into_iter().filter(|o| has_system || *o != AccentSource::System) {
                        let selected = std::mem::discriminant(&o) == std::mem::discriminant(&current);
                        if option_row(ui, o.label(), selected).clicked() {
                            pick = (!selected).then_some(o);
                            ui.close();
                        }
                    }
                });
                // Picking the file opens it, with a starter one written if there's none yet.
                let mut edit = pick == Some(AccentSource::File);
                if let Some(p) = pick {
                    if p == AccentSource::File
                        && let Err(e) = theme::ensure_theme_file(&app.theme_file(), app.base_accent())
                    {
                        log::warn!("theme file: couldn't write {}: {e}", app.theme_file().display());
                    }
                    app.accent_source = p;
                }
                if app.accent_source == AccentSource::File {
                    ui.add_space(8.0);
                    edit |= pill(ui, tr!("settings-edit-file"), None, false).clicked();
                }
                if edit {
                    let file = app.theme_file();
                    if let Err(e) = theme::ensure_theme_file(&file, app.base_accent()) {
                        log::warn!("theme file: couldn't write {}: {e}", file.display());
                    }
                    theme::open_in_editor(&file);
                }
                if let AccentSource::Custom(c) = &mut app.accent_source {
                    ui.add_space(8.0);
                    super::colorpick::button(ui, c, tr!("settings-custom-accent-colour"));
                }
            });
        }
        divider(ui);
        setting_row(ui, tr!("settings-accent-coloured-controls"), Some(tr!("settings-accent-coloured-controls-desc")), |ui| {
            toggle(ui, &mut app.accent_controls, tr!("settings-accent-coloured-controls"));
        });
    });

    let current = crate::preset::get(&app.theme_id).name.clone();
    // Not a card of rows, so it's narrowed here: to the themes that match.
    let shown: Vec<&crate::preset::Preset> = FILTER.with_borrow_mut(|f| {
        f.section = tr!("settings-themes").to_owned();
        crate::preset::all().iter().filter(|p| f.words.is_empty() || theme_match(&f.words, &f.section, &format!("{} {} {}", p.name, p.creators.join(" "), p.blurb))).collect()
    });
    if !shown.is_empty() {
        FILTER.with_borrow_mut(|f| f.total += shown.len());
        section_label(ui, tr!("settings-themes"), settings_value(Some(&current)).as_deref());
        if !filtering() {
            widgets::note(ui, tr!("settings-themes-note"), theme::regular(13.0), theme::text_dim());
            ui.add_space(12.0);
        }
        themes(app, ui, &shown);
    }
    if was_theme != app.theme_id {
        // The blur is baked into the art when it arrives: the same song needs it again.
        app.art_key = None;
        app.request_art();
    }
}

/// Settings › Appearance: cleanly grouped into Mochi mascot, Background & Effects, and Typography & Scale.
fn settings_appearance(app: &mut App, ui: &mut Ui) {
    settings_section(ui, "Linh vật Mochi", None, None, |ui| {
        setting_row(
            ui,
            "Mochi",
            Some("Hiển thị mèo neon Mochi tương tác theo nhịp nhạc trên thanh phát nhạc."),
            |ui| {
                toggle(ui, &mut app.mascot_enabled, "Mochi");
            },
        );
        divider(ui);
        setting_row(
            ui,
            "Hiện Mochi trên Mini View",
            Some("Hiển thị mèo Mochi ngồi ngay phía trên trình phát thu nhỏ (Mini View)."),
            |ui| {
                if toggle(ui, &mut app.mascot_mini_enabled, "Hiện Mochi trên Mini View").changed() {
                    super::mini::set_mascot_mini(app.mascot_mini_enabled);
                }
            },
        );
        if app.mascot_enabled || app.mascot_mini_enabled {
            divider(ui);
            setting_row(
                ui,
                "Viền Mochi theo màu bài hát",
                Some("Mặc định dùng màu Neon thương hiệu; bật để viền và hào quang Mochi hòa tệp theo màu poster đang phát."),
                |ui| {
                    toggle(ui, &mut app.mascot_follow_poster, "Viền Mochi theo màu bài hát");
                },
            );
            divider(ui);
            setting_row(
                ui,
                "Màu lông Mochi",
                Some("Chọn 7 bộ lông mèo cho Mochi (hoặc bấm chuột phải trực tiếp vào Mochi để đổi nhanh)."),
                |ui| {
                    let sz = 25.0;
                    let gap_x = 7.0;
                    let row_w = 7.0 * sz + 6.0 * gap_x;
                    ui.allocate_ui_with_layout(
                        vec2(row_w, sz),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap_x;
                            for &skin in &super::mascot::FurSkin::ALL {
                                let selected = app.mascot.fur_skin == skin;
                                let (rect, resp) = ui.allocate_exact_size(vec2(sz, sz), Sense::click());
                                let resp = resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(skin.label());
                                let c = rect.center();
                                let r = sz * 0.37;
                                let p = ui.painter();
                                if selected {
                                    p.circle_stroke(c, r + 2.8, egui::Stroke::new(1.8, Color32::WHITE));
                                } else if resp.hovered() {
                                    p.circle_stroke(c, r + 2.4, egui::Stroke::new(1.2, theme::glass(0.45)));
                                }
                                super::mascot::paint_fur_swatch(p, c, r, skin);
                                if resp.clicked() {
                                    app.mascot.fur_skin = skin;
                                }
                            }
                        },
                    );
                },
            );
            divider(ui);
            setting_row(
                ui,
                "Màu mắt Mochi",
                Some("Đổi màu tròng mắt của Mochi (hoặc bấm chuột phải trực tiếp vào Mochi để đổi nhanh)."),
                |ui| {
                    let sz = 25.0;
                    let gap_x = 7.0;
                    let gap_y = 7.0;
                    let pill_h = 28.0;
                    let grid_w = 7.0 * sz + 6.0 * gap_x;
                    let grid_h = sz * 2.0 + gap_y + 8.0 + pill_h;
                    ui.allocate_ui_with_layout(
                        vec2(grid_w, grid_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing = vec2(gap_x, gap_y);
                            for row in super::mascot::EyeColor::STATIC_SWATCHES.chunks(7) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap_x;
                                    for &ec in row {
                                        let selected = app.mascot.eye_color == ec;
                                        let ((l_col, _), (r_col, _)) = ec.colors();
                                        let is_black = ec == super::mascot::EyeColor::Black;
                                        let (rect, resp) = ui.allocate_exact_size(vec2(sz, sz), Sense::click());
                                        let resp = resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(ec.label());
                                        let c = rect.center();
                                        let r = sz * 0.37;
                                        let p = ui.painter();
                                        if selected {
                                            p.circle_stroke(c, r + 2.8, egui::Stroke::new(1.8, Color32::WHITE));
                                        } else if resp.hovered() {
                                            p.circle_stroke(c, r + 2.4, egui::Stroke::new(1.2, theme::glass(0.45)));
                                        }
                                        if l_col == r_col {
                                            p.circle_filled(c, r, l_col);
                                        } else {
                                            // Split Odd-Eye swatch (left sapphire / right honey-gold)
                                            p.circle_filled(c, r, r_col);
                                            let mut left_half = Vec::with_capacity(14);
                                            for i in 0..=12 {
                                                let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / 12.0);
                                                left_half.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
                                            }
                                            p.add(egui::Shape::convex_polygon(left_half, l_col, egui::Stroke::NONE));
                                        }
                                        if is_black {
                                            // Crisp white iris ring so Black eye swatch stands out cleanly on dark UI
                                            p.circle_stroke(c, r, egui::Stroke::new(1.4, Color32::from_rgba_unmultiplied(240, 244, 255, 220)));
                                        }
                                        p.circle_filled(c, r * 0.46, Color32::from_rgb(8, 10, 20));
                                        p.circle_filled(c + vec2(-r * 0.18, -r * 0.18), r * 0.18, Color32::WHITE);
                                        if resp.clicked() {
                                            app.mascot.eye_color = ec;
                                        }
                                    }
                                });
                            }
                            ui.add_space(1.0);
                            // Sleek pill option: "Theo màu bài hát" (live dominant poster color!)
                            let follow_sel = app.mascot.eye_color == super::mascot::EyeColor::FollowSong;
                            let live_accent = if app.current().is_some() {
                                theme::legible_accent(theme::poster_accent(ui.ctx()))
                            } else {
                                Color32::from_rgb(255, 208, 70)
                            };
                            let (prect, presp) = ui.allocate_exact_size(vec2(grid_w, pill_h), Sense::click());
                            let presp = presp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Tự động đổi màu mắt Mochi theo màu chủ đạo của bài hát đang phát");
                            let pp = ui.painter();
                            let bg = if follow_sel {
                                theme::glass(0.20)
                            } else if presp.hovered() {
                                theme::glass(0.12)
                            } else {
                                theme::glass(0.06)
                            };
                            let stroke = if follow_sel {
                                egui::Stroke::new(1.5, Color32::WHITE)
                            } else {
                                egui::Stroke::new(1.0, theme::glass(0.18))
                            };
                            pp.rect_filled(prect, pill_h * 0.5, bg);
                            pp.rect_stroke(prect, pill_h * 0.5, stroke, egui::StrokeKind::Inside);
                            let label_galley = pp.layout_no_wrap(
                                "Theo màu bài hát".to_string(),
                                theme::semibold(11.5),
                                theme::text(),
                            );
                            let dot_d = 12.4;
                            let inner_gap = 7.0;
                            let content_w = dot_d + inner_gap + label_galley.size().x;
                            let start_x = prect.center().x - content_w * 0.5;
                            let dot_c = pos2(start_x + dot_d * 0.5, prect.center().y);
                            pp.circle_filled(dot_c, 6.2, live_accent);
                            pp.circle_filled(dot_c, 2.8, Color32::from_rgb(8, 10, 20));
                            pp.circle_filled(dot_c + vec2(-1.2, -1.2), 1.1, Color32::WHITE);
                            pp.galley(
                                pos2(start_x + dot_d + inner_gap, prect.center().y - label_galley.size().y * 0.5),
                                label_galley,
                                theme::text(),
                            );
                            if presp.clicked() {
                                app.mascot.eye_color = super::mascot::EyeColor::FollowSong;
                            }
                        },
                    );
                },
            );
        }
    });
    settings_section(ui, "Nền & Hiệu ứng", None, None, |ui| {
        setting_row(ui, tr!("settings-animated-background"), Some(tr!("settings-animated-background-desc")), |ui| {
            toggle(ui, &mut app.anim_bg, tr!("settings-animated-background"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-background-speed"), Some(tr!("settings-background-speed-desc")), |ui| {
            percent_stepper(ui, &mut app.bg_speed, super::shell::BG_SPEED, tr!("settings-faster"), tr!("settings-slower"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-background-brightness"), Some(tr!("settings-background-brightness-desc")), |ui| {
            percent_stepper(ui, &mut app.bg_brightness, super::shell::BG_BRIGHTNESS, tr!("settings-brighter"), tr!("settings-darker"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-dim-bright-covers"), Some(tr!("settings-dim-bright-covers-desc")), |ui| {
            toggle(ui, &mut app.dim_bright, tr!("settings-dim-bright-covers"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-visualizer"), Some(tr!("settings-visualizer-desc")), |ui| {
            if toggle(ui, &mut app.visualizer, tr!("settings-visualizer")).changed() {
                app.audio.set_spectrum(app.visualizer);
            }
        });
        if crate::backdrop::supported() {
            divider(ui);
            settings_backdrop(app, ui);
        }
        if super::titlebar::custom() {
            divider(ui);
            setting_row(ui, tr!("settings-classic-title-bar"), Some(tr!("settings-classic-title-bar-desc")), |ui| {
                toggle(ui, &mut app.classic_titlebar, tr!("settings-classic-title-bar"));
            });
        }
    });
    settings_section(ui, "Chữ & Tỷ lệ", None, None, |ui| {
        setting_row(ui, tr!("settings-font"), Some(tr!("settings-font-desc")), |ui| {
            if let Some(name) = font_picker(ui) {
                theme::set_font_choice(&name);
                // Applied again next frame. Not None: that's the first frame, which adds a texture loader.
                app.chrome_applied = Some(String::new());
            }
        });
        divider(ui);
        settings_zoom(ui);
    });
}

/// Settings › Appearance › Zoom: the size of everything, as Ctrl + plus / minus sets it.
fn settings_zoom(ui: &mut Ui) {
    const STEPS: [f32; 9] = [0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
    let pct = |z: f32| format!("{}%", (z * 100.0).round() as i32);
    let zoom = ui.ctx().zoom_factor();
    let mut pick = None;
    setting_row(ui, tr!("settings-zoom"), Some(tr!("settings-zoom-desc")), |ui| {
        let btn = dropdown_button(ui, &pct(zoom), 120.0, tr!("settings-zoom"));
        widgets::menu_popup(&btn).show(|ui| {
            widgets::menu_body(ui, 120.0);
            for z in STEPS {
                if option_row(ui, &pct(z), (z - zoom).abs() < 0.005).clicked() {
                    pick = Some(z);
                    ui.close();
                }
            }
        });
    });
    if let Some(z) = pick {
        ui.ctx().set_zoom_factor(z);
    }
}

/// Settings › General › Language & Region: unified app language, song info language, and country.
fn settings_language_and_region(app: &mut App, ui: &mut Ui) {
    use crate::i18n;
    use crate::locale::{self, COUNTRIES, LANGUAGES};
    let system = tr!("settings-language-system", language = i18n::name(i18n::resolve(None)));
    let mut pick = app.locale;
    settings_section(ui, tr!("settings-language"), None, None, |ui| {
        setting_row(ui, tr!("settings-language"), Some(tr!("settings-language-desc")), |ui| {
            let current = app.language.as_deref().map_or_else(|| system.clone(), i18n::name);
            if let Some(choice) = language_picker(ui, &current, tr!("settings-language"), app.language.as_deref(), Some(&system), |lang| lang.locale) {
                app.language = choice.map(str::to_owned);
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-song-info-language"), Some(tr!("settings-song-info-language-desc")), |ui| {
            let current = locale::language(pick.hl).map_or_else(|| pick.hl.to_owned(), locale::language_label);
            let btn = dropdown_button(ui, &current, 210.0, tr!("settings-song-info-language"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 260.0);
                dropdown_list(ui, 320.0, |ui| {
                    for l in LANGUAGES {
                        if option_row(ui, &locale::language_label(l), l.0 == pick.hl).clicked() {
                            pick.hl = l.0;
                            ui.close();
                        }
                    }
                });
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-song-info-country"), Some(tr!("settings-song-info-country-desc")), |ui| {
            let current = i18n::country_name(pick.gl);
            let btn = dropdown_button(ui, &current, 210.0, tr!("settings-song-info-country"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 260.0);
                dropdown_list(ui, 320.0, |ui| {
                    for c in COUNTRIES {
                        if option_row(ui, &i18n::country_name(c.0), c.0 == pick.gl).clicked() {
                            pick.gl = c.0;
                            ui.close();
                        }
                    }
                });
            });
        });
    });
    if pick != app.locale {
        app.locale = pick;
        app.set_locale();
    }
}

/// Both settings use identical language rows. Interface language also offers the system default.
fn language_picker(
    ui: &mut Ui,
    current: &str,
    label: &str,
    selected: Option<&str>,
    system: Option<&str>,
    code: impl Fn(&crate::i18n::Language) -> &'static str,
) -> Option<Option<&'static str>> {
    let button = dropdown_button(ui, current, 210.0, label);
    let mut pick = None;
    widgets::menu_popup(&button).show(|ui| {
        widgets::menu_body(ui, 260.0);
        dropdown_list(ui, 320.0, |ui| {
            if let Some(system) = system
                && option_row(ui, system, selected.is_none()).clicked()
            {
                pick = Some(None);
                ui.close();
            }
            for language in crate::i18n::LANGUAGES {
                let code = code(language);
                let checked = selected == Some(code);
                let row = option_row(ui, &crate::i18n::name(language.locale), checked);
                if checked && button.clicked() {
                    row.scroll_to_me(Some(egui::Align::Center));
                }
                if row.clicked() {
                    pick = Some(Some(code));
                    ui.close();
                }
            }
        });
    });
    pick
}

/// Settings › General › Home: the sections hidden from Home (each one's ⋮ › Hide this
/// section), each with a button that brings it back.
fn settings_home(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-hidden-home"), None, None, |ui| {
        if app.hidden_home.is_empty() {
            // As tall as a setting row, the line centered in it like a row's text.
            let text = tr!("settings-hidden-home-none");
            if !filter_show(ui, text) {
                return;
            }
            let w = ui.available_width();
            let base = widgets::ui_base();
            let g = widgets::galley_based(ui, text, theme::regular(13.0), theme::text_dim(), w, base);
            let (rect, _) = ui.allocate_exact_size(vec2(w, (g.size().y + 26.0).max(58.0)), Sense::hover());
            let x = if base.is_some() { rect.right() - g.size().x } else { rect.left() };
            ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, theme::text_dim());
            return;
        }
        let mut show = None;
        for (i, t) in app.hidden_home.iter().enumerate() {
            if i > 0 {
                divider(ui);
            }
            let row_label = home_label(t).to_owned();
            let mut clicked = false;
            if let Some(row_resp) = setting_row_response(ui, &row_label, None, 210.0, |ui| {
                clicked = widgets::pill(ui, tr!("settings-hidden-home-show"), None, false).clicked();
            }) && clicked
            {
                super::dissolve::trigger(ui.ctx(), super::dissolve::DissolveSpec::row(row_resp.rect, 8.0, row_label, None));
                show = Some(i);
            }
        }
        if let Some(i) = show {
            app.hidden_home.remove(i);
        }
    });
}

/// Settings › Window.
fn settings_window(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-window"), None, None, |ui| {
        setting_row(ui, tr!("settings-open-on"), Some(tr!("settings-open-on-desc")), |ui| {
            let current = super::start_page_label(&app.start_page);
            let btn = dropdown_button(ui, &current, 200.0, tr!("settings-open-on"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 200.0);
                for (_, page) in super::START_PAGES {
                    // Podcasts is a Library tab only with Settings › Playback › Show podcasts on.
                    if page == Page::Library(LibTab::Podcasts) && !app.show_podcasts && app.start_page != page {
                        continue;
                    }
                    if option_row(ui, &super::start_page_label(&page), page == app.start_page).clicked() {
                        app.start_page = page;
                        ui.close();
                    }
                }
            });
        });
        if crate::autostart::supported() {
            use crate::autostart::Start;
            divider(ui);
            let label = |s: Start| match s {
                Start::Off => tr!("settings-autostart-off"),
                Start::Window => tr!("settings-autostart-window"),
                Start::Minimized => tr!("settings-autostart-minimized"),
                Start::Tray => tr!("settings-autostart-tray"),
            };
            setting_row(ui, tr!("settings-autostart"), Some(tr!("settings-autostart-desc")), |ui| {
                let btn = dropdown_button(ui, label(app.autostart), 200.0, tr!("settings-autostart"));
                widgets::menu_popup(&btn).show(|ui| {
                    widgets::menu_body(ui, 200.0);
                    for s in Start::ALL {
                        if option_row(ui, label(s), s == app.autostart).clicked() {
                            app.set_autostart(s);
                            ui.close();
                        }
                    }
                });
            });
            if let Some(e) = &app.autostart_error {
                ui.label(RichText::new(e).font(theme::regular(12.5)).color(theme::RED));
                ui.add_space(8.0);
            }
        }
        if crate::notify::SUPPORTED {
            divider(ui);
            let ok = crate::notify::available();
            let desc = if ok {
                tr!("settings-song-notifications-desc")
            } else {
                tr!("settings-song-notifications-unavailable")
            };
            ui.add_enabled_ui(ok, |ui| {
                setting_row(ui, tr!("settings-song-notifications"), Some(desc), |ui| {
                    toggle(ui, &mut app.song_notifications, tr!("settings-song-notifications"));
                });
            });
        }
        divider(ui);
        setting_row(ui, tr!("settings-media-controls"), Some(tr!("settings-media-controls-desc")), |ui| {
            if toggle(ui, &mut app.media_controls, tr!("settings-media-controls")).changed()
                && let Some(m) = &mut app.media
            {
                m.set_enabled(app.media_controls);
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-collapse-sidebar"), Some(tr!("settings-collapse-sidebar-desc")), |ui| {
            // What shows: a theme that starts as a rail turns the setting around.
            let mut collapsed = super::shell::is_rail(app);
            if toggle(ui, &mut collapsed, tr!("settings-collapse-sidebar")).changed() {
                app.sidebar_collapsed = !app.sidebar_collapsed;
            }
        });
    });
}

/// Settings › Advanced: platform-specific window options (hidden on macOS when empty).
fn settings_advanced(app: &mut App, ui: &mut Ui) {
    if !cfg!(target_os = "linux") && !cfg!(windows) {
        let _ = (app, ui);
        return;
    }
    settings_section(ui, tr!("settings-advanced"), None, None, |ui| {
        if cfg!(target_os = "linux") {
            use super::titlebar::Choice;
            let dir = app.backend.data_dir().to_owned();
            let saved = Choice::load(&dir);
            setting_row(ui, tr!("settings-title-bar"), Some(tr!("settings-title-bar-desc")), |ui| {
                let btn = dropdown_button(ui, saved.label(), 120.0, tr!("settings-title-bar"));
                widgets::menu_popup(&btn).show(|ui| {
                    widgets::menu_body(ui, 120.0);
                    for c in Choice::ALL {
                        if option_row(ui, c.label(), c == saved).clicked() {
                            if let Err(e) = c.save(&dir) {
                                log::warn!("title bar: couldn't save the setting: {e}");
                            }
                            ui.close();
                        }
                    }
                });
            });
        }
        if cfg!(windows) {
            let title = tr!("settings-disable-rtss");
            let desc = tr!("settings-disable-rtss-desc");
            setting_row(ui, title, Some(desc), |ui| {
                if toggle(ui, &mut app.disable_rtss, title).changed()
                    && let Err(e) = crate::rtss::save(app.backend.data_dir(), app.disable_rtss)
                {
                    log::warn!("rtss: couldn't save the setting: {e}");
                }
            });
        }
    });
}

/// Settings › Mini player: grouped into Display & Style and Window Behavior.
fn settings_mini(app: &mut App, ui: &mut Ui) {
    use super::mini;
    let dir = app.backend.data_dir().to_owned();
    let opengl = crate::renderer::active() == crate::renderer::Renderer::OpenGl;
    let desc = if opengl {
        tr!("settings-pill-mini-player-desc")
    } else {
        tr!("settings-pill-mini-player-desc-needs-opengl")
    };
    settings_section(ui, "Hiển thị & Phong cách", None, None, |ui| {
        ui.add_enabled_ui(opengl, |ui| {
            setting_row(ui, tr!("settings-pill-mini-player"), Some(desc), |ui| {
                let mut on = opengl && mini::pill_saved(&dir);
                if toggle(ui, &mut on, tr!("settings-pill-mini-player")).changed()
                    && let Err(e) = mini::save_pill(&dir, on)
                {
                    log::warn!("mini player: couldn't save the style: {e}");
                }
            });
            divider(ui);
            setting_row(ui, tr!("settings-mini-autohide"), Some(tr!("settings-mini-autohide-desc")), |ui| {
                toggle(ui, &mut app.mini.lyrics_autohide, tr!("settings-mini-autohide"));
            });
            divider(ui);
            setting_row(ui, tr!("settings-mini-pill-extended"), Some(tr!("settings-mini-pill-extended-desc")), |ui| {
                toggle(ui, &mut app.mini.pill_extended, tr!("settings-mini-pill-extended"));
            });
            divider(ui);
            setting_row(ui, tr!("settings-mini-cover-bg"), Some(tr!("settings-mini-cover-bg-desc")), |ui| {
                toggle(ui, &mut app.mini.cover_bg, tr!("settings-mini-cover-bg"));
            });
            if app.mini.cover_bg {
                divider(ui);
                setting_row_wide(ui, tr!("settings-mini-cover-blur"), None, SLIDER_W, |ui| {
                    step_slider(ui, &mut app.mini.cover_blur, (0.0, 10.0, 1.0), Some(0.0), |v| format!("{}", v.round() as u32), tr!("settings-mini-cover-blur"));
                });
                divider(ui);
                setting_row_wide(ui, tr!("settings-mini-cover-opacity"), None, SLIDER_W, |ui| {
                    step_slider_home(ui, &mut app.mini.cover_opacity, (0.0, 100.0, 1.0), Some(0.0), Some(100.0), |v| format!("{}%", v.round() as u32), tr!("settings-mini-cover-opacity"));
                });
            }
            divider(ui);
            setting_row_wide(ui, tr!("settings-mini-pill-opacity"), Some(tr!("settings-mini-pill-opacity-desc")), SLIDER_W, |ui| {
                step_slider_home(ui, &mut app.mini.pill_opacity, (10.0, 100.0, 1.0), Some(10.0), Some(100.0), |v| format!("{}%", v.round() as u32), tr!("settings-mini-pill-opacity"));
            });
        });
    });
    settings_section(ui, "Hành vi cửa sổ", None, None, |ui| {
        setting_row(ui, tr!("settings-auto-mini-player"), Some(tr!("settings-auto-mini-player-desc")), |ui| {
            toggle(ui, &mut app.auto_mini_on_focus_loss, tr!("settings-auto-mini-player"));
        });
        divider(ui);
        setting_row(ui, tr!("settings-keep-on-top"), Some(tr!("settings-keep-on-top-desc")), |ui| {
            let mut on = app.mini.pinned;
            if toggle(ui, &mut on, tr!("settings-keep-on-top")).changed() {
                app.mini.set_pinned(ui.ctx(), on);
            }
        });
        #[cfg(target_os = "macos")]
        ui.add_enabled_ui(app.mini.pinned, |ui| {
            divider(ui);
            setting_row(ui, tr!("settings-mini-all-spaces"), Some(tr!("settings-mini-all-spaces-desc")), |ui| {
                toggle(ui, &mut app.mini.all_spaces, tr!("settings-mini-all-spaces"));
            });
        });
        divider(ui);
        setting_row(ui, tr!("settings-mini-swipe"), Some(tr!("settings-mini-swipe-desc")), |ui| {
            toggle(ui, &mut app.mini.swipe_to_corner, tr!("settings-mini-swipe"));
        });
        if crate::wayland_session() {
            divider(ui);
            setting_row(ui, tr!("settings-keep-on-top-wayland"), Some(tr!("settings-keep-on-top-wayland-desc")), |ui| {
                toggle(ui, &mut app.mini_x11, tr!("settings-keep-on-top-wayland"));
            });
        }
    });
}

/// Settings › Appearance › Window material: Windows 11's Mica, Mica Alt or Acrylic.
fn settings_backdrop(app: &mut App, ui: &mut Ui) {
    use crate::backdrop::{self, Backdrop};
    let saved = backdrop::load(app.backend.data_dir());
    let opengl = crate::renderer::active() == crate::renderer::Renderer::OpenGl;
    let desc = if opengl { tr!("settings-window-material-desc") } else { tr!("settings-window-material-desc-needs-opengl") };
    let mut pick = None;
    ui.add_enabled_ui(opengl, |ui| {
        setting_row(ui, tr!("settings-window-material"), Some(desc), |ui| {
            let btn = dropdown_button(ui, saved.label(), 160.0, tr!("settings-window-material"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 160.0);
                for b in Backdrop::ALL {
                    if option_row(ui, b.label(), b == saved).clicked() {
                        pick = Some(b);
                        ui.close();
                    }
                }
            });
        });
    });
    if let Some(b) = pick
        && let Err(e) = backdrop::save(app.backend.data_dir(), b)
    {
        log::warn!("backdrop: couldn't save the setting: {e}");
    }
}

/// Settings › App icon.
#[allow(dead_code)]
fn settings_app_icon(app: &mut App, ui: &mut Ui) {
    // Linux desktops take the icon from the app's menu entry.
    let (what, more) = if cfg!(target_os = "linux") {
        (tr!("settings-app-icon-note-linux"), "")
    } else {
        (tr!("settings-app-icon-note"), " A pinned taskbar icon can take a moment to catch up.")
    };
    settings_section(ui, tr!("settings-app-icon"), Some(crate::appicon::get(app.app_icon).name()), Some(&format!("{what}.{more}")), |ui| {
        if filter_show(ui, what) {
            ui.add_space(14.0);
            app_icons(app, ui);
            ui.add_space(14.0);
        }
        divider(ui);
        setting_row(ui, tr!("settings-preview"), Some(tr!("settings-preview-desc")), |ui| {
            icon_preview(ui, crate::appicon::get(app.app_icon));
        });
    });
}

/// Settings › Connections (removed from streamlined Settings UI).
#[allow(dead_code)]
fn settings_connections(app: &mut App, ui: &mut Ui) {
    let mut remote_enabled = app.remote_enabled;
    settings_section(ui, tr!("settings-connections"), None, None, |ui| {
        setting_row(ui, tr!("settings-stream-deck"), Some(tr!("settings-stream-deck-desc")), |ui| {
            toggle(ui, &mut remote_enabled, tr!("settings-stream-deck"));
        });
        divider(ui);
        let busy = app.lastfm_busy.load(Ordering::Relaxed);
        let available = crate::lastfm::available();
        let desc = match &app.lastfm_user {
            Some(name) => tr!("settings-lastfm-connected", name = name.as_str()),
            None if !available => tr!("settings-lastfm-unavailable").to_owned(),
            None if busy => tr!("settings-lastfm-allow").to_owned(),
            None => tr!("settings-lastfm-desc").to_owned(),
        };
        let (mut connect, mut disconnect) = (false, false);
        setting_row(ui, "Last.fm", Some(&desc), |ui| {
            if app.lastfm_user.is_some() {
                disconnect = pill(ui, tr!("settings-disconnect"), None, false).clicked();
            } else if busy {
                widgets::loader(ui);
            } else if available {
                connect = pill(ui, tr!("settings-connect"), None, false).clicked();
            }
        });
        if connect {
            app.lastfm_sign_in();
        }
        if disconnect {
            app.lastfm_sign_out();
        }
        divider(ui);
        let busy = app.listenbrainz_busy.load(Ordering::Relaxed);
        let desc = match (&app.listenbrainz_user, crate::listenbrainz::server_host()) {
            (Some(name), Some(server)) => tr!("settings-listenbrainz-connected-server", name = name.as_str(), server = server),
            (Some(name), None) => tr!("settings-listenbrainz-connected", name = name.as_str()),
            (None, _) => tr!("settings-listenbrainz-desc").to_owned(),
        };
        let (mut connect, mut disconnect) = (false, false);
        let typed = !app.listenbrainz_token.trim().is_empty();
        setting_row(ui, "ListenBrainz", Some(&desc), |ui| {
            if app.listenbrainz_user.is_some() {
                disconnect = pill(ui, tr!("settings-disconnect"), None, false).clicked();
            } else if busy {
                widgets::loader(ui);
            } else {
                connect = pill(ui, tr!("settings-connect"), None, typed).clicked() && typed;
            }
        });
        // Shown with its row in a search.
        if app.listenbrainz_user.is_none() && filter_hit(&format!("ListenBrainz {desc}")) {
            let resp = super::text_field(ui, tr!("settings-user-token"), &mut app.listenbrainz_token, false, tr!("settings-listenbrainz-token-hint"));
            connect |= typed && !busy && resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                ui.hyperlink_to(widgets::ui_text(tr!("settings-listenbrainz-token-link"), theme::regular(12.5), if theme::light() { Color32::from_rgb(0, 102, 204) } else { Color32::from_rgb(62, 166, 255) }), "https://listenbrainz.org/settings/");
            });

            ui.add_space(12.0);
            let resp = super::text_field(ui, tr!("settings-listenbrainz-server"), &mut app.listenbrainz_server, false, tr!("settings-listenbrainz-server-hint"));
            connect |= typed && !busy && resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(12.0);
        }
        if connect {
            app.listenbrainz_connect();
        }
        if disconnect {
            app.listenbrainz_sign_out();
        }
    });
    app.remote_enabled = remote_enabled;
}

/// Settings › About (Liner-inspired Brand Hero Card + Update Check + all existing Muziz details & credits).
fn settings_about(app: &mut App, ui: &mut Ui) {
    let version = crate::update::display_version();
    let build = crate::update::build_number();

    // 1. Liner-style Hero Brand Card (with Figma MUZIZ vector watermark filling full card width)
    if !filtering() {
        const WM_SVG: &str = include_str!("../../assets/muziz-watermark.svg");
        const WM_VB_W: f32 = 1136.99;
        const WM_VB_H: f32 = 374.91;

        let short_ver = env!("CARGO_PKG_VERSION");
        let w = ui.available_width();
        let light = theme::light();
        let card_h = 252.0;
        let (card, _) = ui.allocate_exact_size(vec2(w, card_h), Sense::hover());
        let card_bg = if light { Color32::from_rgb(240, 240, 244) } else { Color32::from_rgb(26, 26, 29) };
        let card_rim = if light { Color32::from_black_alpha(18) } else { Color32::from_white_alpha(14) };
        ui.painter().rect_filled(card, 16.0, card_bg);
        ui.painter().rect_stroke(card, 16.0, egui::Stroke::new(1.0, card_rim), egui::StrokeKind::Inside);

        // Official Figma MY MUZIZ vector wordmark watermark (`4192:23998`), filling max card width edge-to-edge.
        let wm_id = egui::Id::unique("muziz-about-watermark-tex-v4");
        let wm_tex = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(wm_id)).unwrap_or_else(|| {
            let elements = super::svg_icon::parse_svg_elements(WM_SVG);
            let (pw, ph) = (1137usize, 375usize);
            let alpha = super::svg_icon::rasterize_svg_alpha_rect(&elements, WM_VB_W, WM_VB_H, pw, ph);
            let pixels: Vec<Color32> = alpha
                .into_iter()
                .map(|a| Color32::from_rgba_unmultiplied(255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8))
                .collect();
            let img = egui::ColorImage::new([pw, ph], pixels);
            let handle = ui.ctx().load_texture("muziz-about-watermark", img, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(wm_id, handle.clone()));
            handle
        });
        let max_w = (card.width() - 36.0).max(120.0);
        let max_h = (card.height() - 32.0).max(80.0);
        let scale = (max_w / WM_VB_W).min(max_h / WM_VB_H);
        let wm_rect = Rect::from_center_size(card.center(), vec2(WM_VB_W * scale, WM_VB_H * scale));
        let wm_tint = if light { Color32::from_black_alpha(14) } else { Color32::from_white_alpha(14) };
        let wm_painter = ui.painter().with_clip_rect(card);
        wm_painter.image(wm_tex.id(), wm_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), wm_tint);

        // Top-left: Muziz app icon + bold "Muziz"
        let pad = 24.0;
        let icon_r = Rect::from_min_size(pos2(card.left() + pad, card.top() + pad), Vec2::splat(38.0));
        icon_at(ui, crate::appicon::get(app.app_icon), icon_r);
        ui.painter().text(
            pos2(card.left() + pad, icon_r.bottom() + 14.0),
            Align2::LEFT_TOP,
            "Muziz",
            theme::bold(21.0),
            theme::text(),
        );

        // Top-right: status badge with glowing emerald dot `● v{short_ver}`
        let badge_txt = format!("v{short_ver}");
        let badge_g = ui.fonts_mut(|f| f.layout_no_wrap(badge_txt.clone(), theme::semibold(12.5), theme::text()));
        let badge_w = badge_g.size().x + 34.0;
        let badge_h = 28.0;
        let badge_r = Rect::from_min_size(pos2(card.right() - pad - badge_w, card.top() + pad), vec2(badge_w, badge_h));
        let badge_bg = if light { Color32::from_black_alpha(12) } else { Color32::from_white_alpha(16) };
        ui.painter().rect_filled(badge_r, badge_h * 0.5, badge_bg);
        ui.painter().circle_filled(pos2(badge_r.left() + 13.0, badge_r.center().y), 3.8, LINER_ONLINE);
        ui.painter().galley(pos2(badge_r.left() + 23.0, badge_r.center().y - badge_g.size().y * 0.5), badge_g, theme::text());

        // Middle: `Client {short_ver} (native) · Build {build}` + prominent white Check for updates button
        let mid_y = card.top() + 114.0;
        ui.painter().text(
            pos2(card.left() + pad, mid_y),
            Align2::LEFT_TOP,
            format!("Client {short_ver} (native) · Build {build}"),
            theme::regular(13.0),
            theme::text_dim(),
        );

        let upd_state = app.updater.as_ref().map(|u| u.state()).unwrap_or(crate::update::State::Idle);
        let (btn_label, btn_icon, btn_ready, btn_busy, dl_pct, status_note): (String, char, bool, bool, Option<f32>, Option<&'static str>) = match &upd_state {
            crate::update::State::Checking => ("Đang kiểm tra...".to_owned(), icon::HISTORY, false, true, None, None),
            crate::update::State::Downloading { version: v, percent } => (
                format!("Đang tải v{v} · {percent}%"),
                icon::DOWNLOAD,
                false,
                true,
                Some((*percent as f32 / 100.0).clamp(0.0, 1.0)),
                None,
            ),
            crate::update::State::Ready { version: v, .. } => (
                format!("Khởi động lại · v{v}"),
                icon::CHECK,
                true,
                false,
                None,
                Some("Đã tải xong — sẵn sàng cài đặt"),
            ),
            crate::update::State::Available { version: v, .. } => (
                format!("Tải bản mới · v{v}"),
                icon::DOWNLOAD,
                true,
                false,
                None,
                Some("Có bản phát hành mới trên GitHub"),
            ),
            crate::update::State::UpToDate => ("Kiểm tra cập nhật".to_owned(), icon::HISTORY, false, false, None, Some("Đã là bản mới nhất")),
            crate::update::State::RateLimited { .. } => ("Kiểm tra cập nhật".to_owned(), icon::HISTORY, false, false, None, Some("GitHub tạm giới hạn, sẽ thử lại sau")),
            crate::update::State::Failed(_) => ("Thử kiểm tra lại".to_owned(), icon::HISTORY, false, false, None, Some("Không thể kết nối GitHub")),
            crate::update::State::Idle => ("Kiểm tra cập nhật".to_owned(), icon::HISTORY, false, false, None, None),
        };
        let btn_g = ui.fonts_mut(|f| f.layout_no_wrap(btn_label.clone(), theme::semibold(13.5), Color32::WHITE));
        let btn_w = (btn_g.size().x + 56.0).clamp(196.0, (card.width() - pad * 2.0).max(196.0));
        let upd_rect = Rect::from_min_size(pos2(card.left() + pad, mid_y + 26.0), vec2(btn_w, 38.0));
        let sense = if btn_busy { Sense::hover() } else { Sense::click() };
        let upd_resp = named(ui.interact(upd_rect, ui.scope_id().with("about-check-update"), sense), &btn_label);
        let upd_resp = if btn_busy { upd_resp } else { upd_resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
        let uh = theme::anim_bool(ui.ctx(), upd_resp.id.with("h"), !btn_busy && upd_resp.hovered(), 0.14);
        let (upd_bg, upd_fg) = if btn_ready {
            (theme::lerp_color(LINER_ONLINE, Color32::from_rgb(56, 224, 128), uh), Color32::from_rgb(10, 22, 14))
        } else if light {
            (theme::lerp_color(Color32::from_gray(24), Color32::from_gray(44), uh), Color32::WHITE)
        } else {
            (theme::lerp_color(Color32::from_rgb(228, 228, 232), Color32::WHITE, uh), Color32::from_rgb(16, 16, 20))
        };
        ui.painter().rect_filled(upd_rect, 11.0, if btn_busy { theme::with_alpha(upd_bg, 0.72) } else { upd_bg });
        if let Some(pct) = dl_pct {
            let fill = Rect::from_min_size(upd_rect.min, vec2(upd_rect.width() * pct, upd_rect.height()));
            ui.painter().with_clip_rect(upd_rect).rect_filled(fill, 11.0, theme::with_alpha(LINER_ONLINE, 0.35));
        }
        widgets::icon_at(ui, pos2(upd_rect.left() + 22.0, upd_rect.center().y), btn_icon, 15.0, upd_fg);
        ui.painter().text(
            pos2(upd_rect.left() + 38.0, upd_rect.center().y),
            Align2::LEFT_CENTER,
            &btn_label,
            theme::semibold(13.5),
            upd_fg,
        );
        if let Some(note) = status_note
            && upd_rect.right() + 180.0 < card.right() - pad
        {
            ui.painter().text(
                pos2(upd_rect.right() + 14.0, upd_rect.center().y),
                Align2::LEFT_CENTER,
                note,
                theme::regular(12.5),
                if btn_ready { LINER_ONLINE } else { theme::text_dim() },
            );
        }
        if upd_resp.clicked() {
            match upd_state {
                crate::update::State::Ready { .. } => app.restart_to_update(ui.ctx()),
                crate::update::State::Available { url, .. } => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
                _ => app.check_for_updates(ui.ctx()),
            }
        }

        // Bottom row of sleek dark pill buttons (Liner-style action links + existing Muziz actions)
        let links_rect = Rect::from_min_size(pos2(card.left() + pad, card.bottom() - pad - 34.0), vec2(card.width() - pad * 2.0, 34.0));
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(links_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        lui.spacing_mut().item_spacing.x = 8.0;
        let link_btn = |ui: &mut Ui, glyph: char, label: &str| -> bool {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), theme::semibold(12.5), theme::text()));
            let bw = g.size().x + 42.0;
            let (r, resp) = ui.allocate_exact_size(vec2(bw, 32.0), Sense::click());
            let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
            let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
            let bg = if light {
                Color32::from_black_alpha((14.0 + 12.0 * h) as u8)
            } else {
                Color32::from_white_alpha((16.0 + 14.0 * h) as u8)
            };
            ui.painter().rect_filled(r, 9.0, bg);
            widgets::icon_at(ui, pos2(r.left() + 16.0, r.center().y), glyph, 14.0, theme::text());
            ui.painter().galley(pos2(r.left() + 29.0, r.center().y - g.size().y * 0.5), g, theme::text());
            resp.clicked()
        };
        if link_btn(&mut lui, icon::COPY, tr!("settings-copy")) {
            ui.ctx().copy_text(format!("Muziz {version} (build {build})"));
            app.toast(tr!("settings-version-copied"));
        }
        if link_btn(&mut lui, icon::FOLDER_OPEN, tr!("settings-log-files")) {
            crate::downloads::open_dir(&crate::data_dir());
        }
        if link_btn(&mut lui, icon::LINK, "GitHub") {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/jungchanwan96-gif/muziz"));
        }
        ui.add_space(16.0);
    }

    // 2. Curated Muziz Details & Open-Source Attributions (no duplicates of Hero Card actions or external source names)
    settings_section(ui, tr!("settings-about"), None, None, |ui| {
        let auto_lbl = tr!("settings-auto-update");
        setting_row(ui, auto_lbl, Some(tr!("settings-auto-update-desc")), |ui| {
            toggle(ui, &mut app.auto_update, auto_lbl);
        });
        divider(ui);
        let build_desc = tr!("settings-about-build-desc", build = crate::update::build_number(), date = crate::update::build_time(), platform = crate::update::build_platform());
        setting_row(ui, tr!("settings-about-build"), Some(&build_desc), |_| {});
        for (title, desc) in [
            (tr!("settings-about-audio"), tr!("settings-about-audio-desc")),
            (tr!("settings-about-license"), tr!("settings-about-license-desc")),
            (tr!("settings-fonts-and-icons"), tr!("settings-about-fonts-credit")),
        ] {
            divider(ui);
            setting_row(ui, title, Some(desc), |_| {});
        }
    });
}

/// Settings › Network: the stream fallback, proxy, and connection test.
fn network(app: &mut App, ui: &mut Ui) {
    use crate::proxy::{self, Setting};
    const HIGHLIGHT_SECS: f64 = 3.0;
    let label = tr!("settings-backup-stream");
    setting_row(ui, label, Some(tr!("settings-backup-stream-desc")), |ui| {
        let response = toggle(ui, &mut app.backup_stream, label);
        let now = ui.input(|input| input.time);
        if std::mem::take(&mut app.reveal_backup_setting) {
            response.scroll_to_me(Some(egui::Align::Center));
            response.request_focus();
            app.backup_setting_highlight_until = now + HIGHLIGHT_SECS;
        }
        let remaining = app.backup_setting_highlight_until - now;
        if remaining > 0.0 {
            let elapsed = (HIGHLIGHT_SECS - remaining) as f32;
            let pulse = 0.5 + 0.5 * (elapsed * std::f32::consts::TAU).cos();
            let fade = (remaining / theme::secs(0.25)).min(1.0) as f32;
            let color = theme::with_alpha(app.accent_color(), (0.2 + 0.8 * pulse) * fade);
            let stroke = egui::Stroke::new(2.0, color);
            ui.painter().rect_stroke(response.rect.expand(4.0), response.rect.height() / 2.0 + 4.0, stroke, egui::StrokeKind::Outside);
            ui.ctx().request_repaint();
        }
        if response.changed() {
            app.backend.set_backup_stream(app.backup_stream);
        }
    });
    divider(ui);
    let same = |a: &Setting, b: &Setting| std::mem::discriminant(a) == std::mem::discriminant(b);
    let mut pick = None;
    setting_row(ui, tr!("settings-proxy"), Some(tr!("settings-proxy-desc")), |ui| {
        let btn = dropdown_button(ui, app.proxy_mode.label(), 220.0, tr!("settings-proxy"));
        widgets::menu_popup(&btn).show(|ui| {
            widgets::menu_body(ui, 220.0);
            for s in [Setting::System, Setting::Off, Setting::Custom(String::new())] {
                if option_row(ui, s.label(), same(&s, &app.proxy_mode)).clicked() {
                    pick = Some(s);
                    ui.close();
                }
            }
        });
    });
    if let Some(s) = pick {
        app.proxy_error = None;
        *app.proxy_test.lock().unwrap() = None;
        app.proxy_mode = s.clone();
        // System and Off take effect as picked; a custom address once it's saved.
        if !matches!(s, Setting::Custom(_)) {
            match proxy::save(app.backend.data_dir(), &s) {
                Ok(()) => app.proxy_saved = s,
                Err(e) => app.proxy_error = Some(format!("{e:#}")),
            }
        }
    }
    match &app.proxy_mode {
        Setting::System => {
            divider(ui);
            // Read from the registry: every couple of seconds, not every frame.
            let now = ui.input(|i| i.time);
            let id = egui::Id::unique("windows-proxy-desc");
            let cached = ui.data(|d| d.get_temp::<(f64, String)>(id)).filter(|(at, _)| now - at < 2.0);
            let desc = match cached {
                Some((_, desc)) => desc,
                None => {
                    let desc = match (proxy::system(), cfg!(windows)) {
                        (Some(p), true) => tr!("settings-proxy-windows-uses", proxy = proxy::redact(&p)),
                        (None, true) => tr!("settings-proxy-windows-none").to_owned(),
                        (Some(p), false) => tr!("settings-proxy-environment-sets", proxy = proxy::redact(&p)),
                        (None, false) => tr!("settings-proxy-environment-none").to_owned(),
                    };
                    ui.data_mut(|d| d.insert_temp(id, (now, desc.clone())));
                    desc
                }
            };
            setting_row(ui, if cfg!(windows) { tr!("settings-windows-proxy") } else { tr!("settings-system-proxy") }, Some(&desc), |_| {});
        }
        Setting::Custom(_) if !filter_hit(tr!("settings-proxy-address")) => {}
        Setting::Custom(_) => {
            divider(ui);
            ui.add_space(12.0);
            super::text_field(ui, tr!("settings-address"), &mut app.proxy_url, false, "http://127.0.0.1:8080 or socks5://user:pass@host:1080");
            ui.add_space(10.0);
            let custom = Setting::Custom(app.proxy_url.trim().to_owned());
            let saved = app.proxy_saved == custom;
            let mut save = false;
            ui.horizontal(|ui| {
                save = pill(ui, if saved { tr!("settings-saved") } else { tr!("settings-save") }, None, !saved).clicked() && !saved;
                ui.add_space(8.0);
                let note = if cfg!(windows) { tr!("settings-proxy-password-note") } else { tr!("settings-proxy-password-note-system") };
                widgets::note(ui, note, theme::regular(12.5), theme::text_dim());
            });
            if save {
                match proxy::save(app.backend.data_dir(), &custom) {
                    Ok(()) => {
                        app.proxy_saved = custom;
                        app.proxy_error = None;
                    }
                    Err(e) => app.proxy_error = Some(format!("{e:#}")),
                }
            }
            ui.add_space(12.0);
        }
        Setting::Off => {}
    }
    if let Some(e) = &app.proxy_error {
        ui.label(RichText::new(e).font(theme::regular(12.5)).color(theme::RED));
        ui.add_space(8.0);
    }
    divider(ui);
    let result = app.proxy_test.lock().unwrap().clone();
    let desc = match &result {
        Some(Some((_, msg))) => msg.clone(),
        Some(None) => tr!("settings-checking").to_owned(),
        None => tr!("settings-proxy-test-desc").to_owned(),
    };
    setting_row(ui, tr!("settings-test-connection"), Some(&desc), |ui| {
        if matches!(result, Some(None)) {
            widgets::loader(ui);
        } else if pill(ui, tr!("settings-test"), None, false).clicked() {
            let s = match &app.proxy_mode {
                Setting::Custom(_) => Setting::Custom(app.proxy_url.trim().to_owned()),
                other => other.clone(),
            };
            let (slot, b) = (app.proxy_test.clone(), app.backend.clone());
            *slot.lock().unwrap() = Some(None);
            app.backend.spawn(async move {
                let out = match proxy::test(&s).await {
                    Ok(t) => (true, tr!("settings-test-working", ms = t.as_millis() as u64)),
                    Err(e) => (false, tr!("settings-test-failed", error = format!("{e:#}"))),
                };
                *slot.lock().unwrap() = Some(Some(out));
                b.wake();
            });
        }
    });
}

/// The icon picker: a tile per icon in even rows, five across (two when that's too tight).
fn app_icons(app: &mut App, ui: &mut Ui) {
    let gap = 12.0;
    let avail = ui.available_width();
    let cols = if avail + gap >= 5.0 * (92.0 + gap) { 5.0 } else { 2.0 };
    let w = ((avail + gap) / cols - gap).floor();
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        ui.horizontal_wrapped(|ui| {
            for v in crate::appicon::ALL {
                if app_icon_tile(ui, v, w, app.app_icon == v.id, app.accent_color()).clicked() {
                    picked = Some(v.id);
                }
            }
        });
    });
    if let Some(id) = picked {
        app.set_app_icon(ui.ctx(), id);
    }
}

fn app_icon_tile(ui: &mut Ui, v: &crate::appicon::Variant, w: f32, selected: bool, accent: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 112.0), Sense::click());
    let resp = named(resp, &tr!("settings-app-icon-named", name = v.name())).on_hover_cursor(egui::CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let s = theme::anim_bool(ui.ctx(), resp.id.with("s"), selected, 0.2);
    let painter = ui.painter();
    painter.rect_filled(rect, theme::corner(12.0), theme::glass(0.03 + 0.04 * h).lerp_to_gamma(theme::with_alpha(accent, 0.14), s));
    let ring = theme::glass(0.06).lerp_to_gamma(accent, s);
    painter.rect_stroke(rect, theme::corner(12.0), egui::Stroke::new(2.0, ring), egui::StrokeKind::Inside);
    icon_at(ui, v, Rect::from_center_size(pos2(rect.center().x, rect.top() + 46.0), Vec2::splat(56.0)));
    // Narrow tiles get a smaller label so "YouTube Music" still fits.
    let font = theme::semibold(if w >= 108.0 { 13.0 } else { 12.0 });
    let label = widgets::galley(ui, v.name(), font.clone(), theme::text(), w - 8.0);
    widgets::text_at(ui, pos2(rect.center().x - label.size().x / 2.0, rect.top() + 84.0), v.name(), font, theme::text(), w - 8.0);
    resp
}

/// The chosen icon on a dark taskbar, as a running app (24 px) and in the tray (16 px).
fn icon_preview(ui: &mut Ui, v: &crate::appicon::Variant) {
    let (rect, _) = ui.allocate_exact_size(vec2(236.0, 48.0), Sense::hover());
    let rect = Rect::from_min_size(pos2(ui.max_rect().right() - 236.0, rect.top()), rect.size());
    let painter = ui.painter();
    painter.rect(rect, 10.0, Color32::from_rgb(28, 28, 28), egui::Stroke::new(1.0, Color32::from_white_alpha(18)), egui::StrokeKind::Inside);
    let mut x = rect.left() + 12.0;
    for c in [Color32::from_rgb(58, 123, 213), Color32::from_rgb(242, 179, 61)] {
        painter.rect_filled(Rect::from_center_size(pos2(x + 18.0, rect.center().y), Vec2::splat(20.0)), 4.0, c);
        x += 42.0;
    }
    let app = Rect::from_center_size(pos2(x + 20.0, rect.center().y), Vec2::splat(40.0));
    painter.rect_filled(app, theme::corner(6.0), Color32::from_white_alpha(18));
    icon_at(ui, v, Rect::from_center_size(app.center() - vec2(0.0, 3.0), Vec2::splat(24.0)));
    painter.rect_filled(Rect::from_center_size(pos2(app.center().x, app.bottom() - 5.0), vec2(14.0, 3.0)), 2.0, Color32::from_rgb(108, 180, 255));
    x = app.right() + 10.0;
    painter.vline(x, Rect::from_center_size(rect.center(), vec2(1.0, 24.0)).y_range(), egui::Stroke::new(1.0, Color32::from_white_alpha(30)));
    icon_at(ui, v, Rect::from_center_size(pos2(x + 20.0, rect.center().y), Vec2::splat(16.0)));
    painter.text(pos2(x + 38.0, rect.center().y), Align2::LEFT_CENTER, "9:41 PM", theme::regular(12.0), Color32::from_gray(230));
}

/// Paint `v` into `rect`, from the ICO entry that fits its size in physical pixels.
fn icon_at(ui: &Ui, v: &crate::appicon::Variant, rect: Rect) {
    let px = (rect.width() * ui.ctx().pixels_per_point()).ceil() as u32;
    let png = v.png(px);
    egui::Image::from_bytes(format!("bytes://app-icon/{}-{}.png", v.id, png.len()), png).paint_at(ui, rect);
}

/// The font setting: the theme's own, a bundled face, or one installed on this PC.
/// Returns the new choice ("" for the theme's).
fn font_picker(ui: &mut Ui) -> Option<String> {
    let current = theme::font_choice();
    let btn = dropdown_button(ui, if current.is_empty() { tr!("settings-themes-font") } else { &current }, 220.0, tr!("settings-font"));
    let just_opened = btn.clicked();
    let mut picked = None;
    widgets::menu_popup(&btn).show(|ui| {
        widgets::menu_body(ui, 220.0);
        dropdown_list(ui, 360.0, |ui| {
            let mut row = |ui: &mut Ui, label: &str, value: &str| {
                let on = current.eq_ignore_ascii_case(value);
                let r = option_row(ui, label, on);
                if on && just_opened {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
                if r.clicked() {
                    picked = Some(value.to_owned());
                    ui.close();
                }
            };
            row(ui, tr!("settings-themes-font"), "");
            for name in theme::BUNDLED_FONTS {
                row(ui, name, name);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                widgets::note(ui, tr!("settings-installed-on-this-pc"), theme::semibold(12.0), theme::text_faint());
            });
            ui.add_space(4.0);
            let ctx = ui.ctx().clone();
            match theme::installed_fonts(move || ctx.request_repaint()) {
                Some(fonts) => {
                    for f in fonts {
                        row(ui, &f.name, &f.name);
                    }
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        widgets::note(ui, tr!("settings-looking-for-fonts"), theme::regular(13.0), theme::text_dim());
                    });
                }
            }
        });
    });
    picked.filter(|p| *p != current)
}

/// The output device that follows the system's choice. On Linux that's ALSA's default,
/// which plays through PipeWire or PulseAudio where they run.
fn system_default() -> &'static str {
    if cfg!(windows) { tr!("settings-windows-default") } else { tr!("settings-system-default") }
}

/// Where the music plays, by name: the sound card's or the speakers', saying so if
/// they're not there. Speakers are found in the background, so this is read afresh.
pub(super) fn destination_label(app: &App) -> String {
    use crate::destination::{self, Destination};
    let missing = || if app.destination_name.is_empty() { tr!("settings-not-connected", name = "?") } else { tr!("settings-not-connected", name = app.destination_name.as_str()) };
    match &app.destination {
        Destination::Local(None) => system_default().to_owned(),
        Destination::Local(Some(id)) => match app.output_devices.iter().find(|d| &d.id == id) {
            Some(d) => d.name.clone(),
            None if app.output_devices.is_empty() => app.destination_name.clone(),
            None => missing(),
        },
        Destination::Remote { members, .. } => match destination::find_all(members) {
            Some(found) => found.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", "),
            None => missing(),
        },
    }
}

fn play_on_picker(app: &mut App, ui: &mut Ui) {
    let btn = dropdown_button(ui, &destination_label(app), 210.0, tr!("settings-output-device"));
    let popup = widgets::menu_popup(&btn);
    play_on_menu(app, btn.clicked(), popup, 340.0);
}

/// "Play on", in `popup` (`opened` this frame): this computer's sound cards, then speakers
/// on the network. For Settings › Playback and the player bar's button.
pub(super) fn play_on_menu(app: &mut App, opened: bool, popup: egui::Popup, width: f32) {
    use crate::destination::{self, Destination};
    // Listed when opened, so a device that just connected shows up. Only then: the player
    // bar draws this every frame, and listing asks the system each time.
    // When speakers began to be looked for, to say so for a while: they answer in seconds.
    let since = egui::Id::unique("play-on-looking");
    if opened {
        let card = match &app.destination {
            Destination::Local(id) => id.as_deref(),
            Destination::Remote { .. } => None,
        };
        app.output_devices = crate::audio::output_devices(card);
        destination::discover();
        // The time first: reading it inside `data_mut` would wait on the lock it holds.
        let now = popup.ctx().input(|i| i.time);
        popup.ctx().data_mut(|d| d.insert_temp(since, now));
    }
    let mut pick: Option<(Destination, String)> = None;
    // It stays open on a pick, to watch the speaker connect or pick again.
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        // Speakers turn up as they answer, and connect a while after they're picked.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        widgets::menu_body(ui, width);
        // As tall as what's in it: it scrolls only past what the window has room for.
        let room = ui.ctx().content_rect().height() - 140.0;
        dropdown_list(ui, room.max(200.0), |ui| {
            super::nowplaying::menu_caption(ui, tr!("settings-this-computer"));
            let speaker = Some(theme::icon::MONITOR_SPEAKER);
            // A sound card plays at once: nothing to watch, so the menu closes as it did.
            if option_row_marked(ui, system_default(), speaker, app.destination == Destination::Local(None)).clicked() {
                pick = Some((Destination::Local(None), String::new()));
                ui.close();
            }
            for d in &app.output_devices {
                if option_row_marked(ui, &d.name, speaker, app.destination == Destination::Local(Some(d.id.clone()))).clicked() {
                    pick = Some((Destination::Local(Some(d.id.clone())), d.name.clone()));
                    ui.close();
                }
            }
            widgets::menu_divider(ui);
            super::nowplaying::menu_caption(ui, tr!("settings-on-your-network"));
            // Speakers need the network looked over, which Windows' firewall asks about:
            // only once it's asked for. The menu stays open for them to turn up. It's the
            // setting in Settings › Playback, so it stays on: its switch turns it off here too.
            let hint = (!app.local_network).then(|| tr!("settings-local-network-hint"));
            if switch_row(ui, theme::icon::AIRPLAY, &mut app.local_network, tr!("settings-local-network"), hint).changed() {
                app.set_local_network();
                if app.local_network {
                    let now = ui.input(|i| i.time);
                    ui.data_mut(|d| d.insert_temp(since, now));
                }
            }
            if !app.local_network {
                return;
            }
            let found = destination::receivers();
            let state = app.audio.remote_state();
            for r in &found {
                if speaker_row(ui, r, app.destination.has(&r.id), &state).clicked() {
                    pick = Some((Destination::speaker(r), r.name.clone()));
                }
            }
            // Looking, for `LOOKING` after it's opened; then nothing, or that there's none.
            const LOOKING: f64 = 8.0;
            let now = ui.input(|i| i.time);
            let looking = ui.data(|d| d.get_temp::<f64>(since)).is_some_and(|t| now - t < LOOKING);
            let note = match (looking, found.is_empty()) {
                (true, true) => Some(tr!("settings-airplay-searching")),
                (true, false) => Some(tr!("settings-speakers-searching-more")),
                (false, true) => Some(tr!("settings-speakers-none")),
                (false, false) => None,
            };
            if let Some(note) = note {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                if looking {
                    spinner(ui, pos2(r.left() + 20.0, r.center().y), 5.0, theme::text_faint());
                }
                widgets::text_at(ui, pos2(r.left() + 38.0, r.center().y - 8.0), note, theme::regular(13.0), theme::text_faint(), r.width() - 50.0);
            }
        });
    });
    if let Some((to, name)) = pick {
        app.audio.send(crate::audio::AudioCmd::SetDestination(to.clone()));
        app.destination = to;
        app.destination_name = name;
    }
}

/// A small circle going round, for something on its way.
fn spinner(ui: &Ui, center: egui::Pos2, radius: f32, color: egui::Color32) {
    let a = ui.input(|i| i.time) as f32 * 6.0;
    let points = (0..16).map(|i| {
        let t = a + i as f32 * 0.28;
        center + vec2(t.cos(), t.sin()) * radius
    });
    ui.painter().add(egui::Shape::line(points.collect(), egui::Stroke::new(1.5, color)));
    // Fifteen updates per second keep the spinner legible without extra layout work.
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
}

/// A speaker on the network in "Play on": its kind's icon, its name and kind, and on the
/// one picked a check, a spinner while it connects, or why it isn't playing under it.
fn speaker_row(ui: &mut Ui, r: &crate::destination::Receiver, selected: bool, state: &crate::audio::RemoteState) -> egui::Response {
    use crate::audio::RemoteState;
    let why = match state {
        RemoteState::Failed(why) if selected => Some(why.as_str()),
        _ => None,
    };
    let mac = in_settings_ui();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if why.is_some() { 52.0 } else if mac { 32.0 } else { 34.0 }), Sense::click());
    let resp = widgets::named(resp, &r.name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    if h > 0.0 || selected {
        let radius = if mac { 7.0 } else { theme::menu_item_radius() };
        ui.painter().rect_filled(rect, radius, settings_option_fill(mac, selected, h));
    }
    let kind = r.best();
    let y = rect.top() + if mac && why.is_none() { 16.0 } else { 17.0 };
    let x = rect.left() + 38.0;
    widgets::icon_at(ui, pos2(rect.left() + 20.0, y), kind.icon(), 15.0, theme::text_dim());
    let label = ui.painter().layout_no_wrap(kind.label().to_owned(), theme::regular(12.0), theme::text_faint());
    // At the edge, leaving room for the check only on the row that has it.
    let label_x = rect.right() - if selected { 36.0 } else { 12.0 } - label.size().x;
    ui.painter().galley(pos2(label_x, y - label.size().y / 2.0), label, theme::text_faint());
    let font = if mac {
        if selected { theme::semibold(13.0) } else { theme::regular(13.0) }
    } else if selected {
        theme::semibold(14.0)
    } else {
        theme::regular(14.0)
    };
    widgets::text_at_elided(ui, pos2(x, y - if mac { 8.0 } else { 9.0 }), &r.name, font, theme::text(), label_x - 10.0 - x);
    if selected {
        let mark = pos2(rect.right() - 16.0, y);
        if *state == RemoteState::Connecting {
            spinner(ui, mark, 6.0, theme::text());
        } else if mac {
            paint_settings_check(ui, mark, theme::text());
        } else {
            widgets::icon_at(ui, mark, theme::icon::CHECK, 15.0, theme::text());
        }
    }
    if let Some(why) = why {
        widgets::text_at_elided(ui, pos2(x, y + 10.0), why, theme::regular(12.0), theme::text_dim(), rect.right() - 16.0 - x);
    }
    resp
}

/// A menu row with a switch at its end, and `hint` under its label: a click anywhere on it
/// turns `on` over. One control; the switch is only drawn, as in the lyrics menu's.
fn switch_row(ui: &mut Ui, mark: char, on: &mut bool, label: &str, hint: Option<&str>) -> egui::Response {
    // The label and hint wrap: in some languages they don't fit on one line beside the switch.
    let w = ui.available_width();
    let label_g = ui.painter().layout(label.to_owned(), theme::regular(14.0), theme::text(), w - 89.0);
    let hint_g = hint.map(|h| ui.painter().layout(h.to_owned(), theme::regular(12.0), theme::text_faint(), w - 50.0));
    let height = 16.0 + label_g.size().y + hint_g.as_ref().map_or(0.0, |g| 1.0 + g.size().y);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height.max(34.0)), Sense::click());
    let mut resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, label));
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    if h > 0.0 {
        let mac = in_settings_ui();
        let radius = if mac { 7.0 } else { theme::menu_item_radius() };
        ui.painter().rect_filled(rect, radius, settings_option_fill(mac, false, h));
    }
    let t = theme::anim_bool(ui.ctx(), resp.id.with("t"), value, 0.16);
    let track = Rect::from_center_size(pos2(rect.right() - 27.0, rect.top() + 17.0), vec2(32.0, 18.0));
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    ui.painter().rect_filled(track, 9.0, theme::lerp_color(theme::glass(0.16 + 0.06 * h), accent, t));
    ui.painter().circle_filled(pos2(egui::lerp(track.left() + 9.0..=track.right() - 9.0, t), track.center().y), 7.0, Color32::WHITE);
    let x = rect.left() + 38.0;
    widgets::icon_at(ui, pos2(rect.left() + 20.0, rect.top() + 17.0), mark, 15.0, theme::text_dim());
    let label_h = label_g.size().y;
    ui.painter().galley(pos2(x, rect.top() + 8.0), label_g, theme::text());
    if let Some(g) = hint_g {
        ui.painter().galley(pos2(x, rect.top() + 9.0 + label_h), g, theme::text_faint());
    }
    resp
}

fn eq_is_vi() -> bool {
    crate::tr!("settings-equalizer").contains("chỉnh")
}

/// Liner-style toggle switch (always rendered with our cobalt-indigo accent, works identically
/// both in Settings and inside the toolbar Equalizer popover).
fn liner_toggle(ui: &mut Ui, on: &mut bool, name: &str) -> egui::Response {
    let [tw, th] = [42.0_f32, 24.0_f32];
    let (rect, mut resp) = ui.allocate_exact_size(vec2(tw, th), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, name));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = theme::anim_bool(ui.ctx(), resp.id.with("t"), value, 0.16);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let light = theme::light();
    let off = if light {
        Color32::from_black_alpha((44.0 + 16.0 * h) as u8)
    } else {
        theme::lerp_color(Color32::from_rgb(54, 54, 58), Color32::from_rgb(68, 68, 74), h)
    };
    let on_col = theme::lerp_color(APP_ICON_ACCENT, APP_ICON_ACCENT_HOVER, h);
    let track_col = theme::lerp_color(off, on_col, t);
    ui.painter().rect_filled(rect, th * 0.5, track_col);
    if !light {
        ui.painter().rect_stroke(rect, th * 0.5, egui::Stroke::new(1.0, Color32::from_white_alpha(24)), egui::StrokeKind::Inside);
    }
    let r = (th - 6.0) * 0.5;
    let cx = egui::lerp((rect.left() + 3.0 + r)..=(rect.right() - 3.0 - r), t);
    let knob = pos2(cx, rect.center().y);
    ui.painter().circle_filled(knob + vec2(0.0, 1.0), r, Color32::from_black_alpha(60));
    ui.painter().circle_filled(knob, r, Color32::WHITE);
    resp
}

/// Liner-style 10-band vertical equalizer sliders (`32 Hz .. 16 kHz`) with live dB readouts
/// above each band, center-origin fill bar, horizontal capsule pill thumb, 0.5 dB snapping,
/// and double-click to reset a band to 0 dB.
fn liner_eq_bands(ui: &mut Ui, gains: &mut crate::audio::eq::Gains, enabled: bool, width: f32) -> bool {
    use crate::audio::eq::{BAND_LABELS, MAX_DB, format_db, snap_db};
    let top_h = 20.0;
    let track_h = 132.0;
    let bot_h = 20.0;
    let total_h = top_h + track_h + bot_h;
    let (rect, _) = ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
    let col_w = rect.width() / 10.0;
    let track_top = rect.top() + top_h + 6.0;
    let track_bot = track_top + track_h - 12.0;
    let mid_y = (track_top + track_bot) * 0.5;
    let mut changed = false;

    for (i, label) in BAND_LABELS.iter().enumerate() {
        let cx = rect.left() + col_w * (i as f32 + 0.5);
        let hit = Rect::from_min_max(pos2(cx - col_w * 0.5, track_top - 8.0), pos2(cx + col_w * 0.5, track_bot + 8.0));
        let id = ui.scope_id().with(("liner-eq-band", i));
        let resp = ui
            .interact(hit, id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);

        if resp.double_clicked() {
            if gains[i].abs() > 0.01 {
                gains[i] = 0.0;
                changed = true;
            }
        } else if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let norm = 1.0 - ((p.y - track_top) / (track_bot - track_top)).clamp(0.0, 1.0);
            let next = snap_db((norm * 2.0 - 1.0) * MAX_DB);
            if (next - gains[i]).abs() > 0.01 {
                gains[i] = next;
                changed = true;
            }
        }

        let g = snap_db(gains[i]);
        let frac = (g / MAX_DB).clamp(-1.0, 1.0);
        let thumb_y = egui::lerp(track_bot..=track_top, (frac + 1.0) * 0.5);
        let h = theme::anim_bool(ui.ctx(), id.with("h"), resp.hovered() || resp.dragged(), 0.12);
        let non_zero = g.abs() >= 0.05;

        // 1. Live numeric dB value above track (`+0.5`, `-2`, `0`)
        let val_text = format_db(g);
        let val_col = if non_zero && enabled {
            Color32::WHITE
        } else if non_zero {
            theme::with_alpha(theme::text(), 0.72)
        } else {
            theme::text_faint()
        };
        let val_font = if non_zero { theme::semibold(11.5) } else { theme::regular(11.5) };
        let vg = ui.painter().layout_no_wrap(val_text, val_font, val_col);
        ui.painter().galley(pos2(cx - vg.size().x * 0.5, rect.top() + 2.0), vg, val_col);

        // 2. Vertical track slot (swells smoothly on hover/drag with soft poster accent glow)
        let accent = theme::legible_accent(theme::current_accent(ui.ctx()));
        let half_w = egui::lerp(2.0..=3.0, h);
        let track_rect = Rect::from_min_max(pos2(cx - half_w, track_top), pos2(cx + half_w, track_bot));
        ui.painter().rect_filled(track_rect, half_w, theme::glass(0.12 + 0.05 * h));

        // 3. Center-origin active fill bar from 0 dB to thumb
        if non_zero {
            let y0 = mid_y.min(thumb_y);
            let y1 = mid_y.max(thumb_y);
            let fill_col = if enabled { accent } else { Color32::from_white_alpha(95) };
            let active_rect = Rect::from_min_max(pos2(cx - half_w, y0), pos2(cx + half_w, y1));
            if enabled && h > 0.01 {
                ui.painter().rect_filled(active_rect.expand2(vec2(2.6, 1.0)), half_w + 2.6, theme::with_alpha(fill_col, 0.20 * h));
            }
            ui.painter().rect_filled(active_rect, half_w, fill_col);
        }

        // 4. Liner-style horizontal capsule pill thumb (`16 x 9.5`)
        let pill_w = (col_w * 0.54).clamp(14.0, 18.0) + 1.5 * h;
        let pill_h = 9.5 + 0.8 * h;
        let thumb_rect = Rect::from_center_size(pos2(cx, thumb_y), vec2(pill_w, pill_h));
        let thumb_col = if enabled {
            theme::lerp_color(Color32::from_rgb(206, 208, 214), Color32::WHITE, (h + if non_zero { 0.35 } else { 0.0 }).min(1.0))
        } else {
            theme::lerp_color(Color32::from_rgb(156, 158, 164), Color32::from_rgb(190, 192, 198), h)
        };
        ui.painter().rect_filled(thumb_rect.translate(vec2(0.0, 1.0)), pill_h * 0.5, Color32::from_black_alpha(70));
        ui.painter().rect_filled(thumb_rect, pill_h * 0.5, thumb_col);

        // 5. Frequency label below track (`32 .. 16k`)
        let lbl_col = if resp.hovered() || resp.dragged() { theme::text() } else { theme::text_faint() };
        let lg = ui.painter().layout_no_wrap((*label).to_owned(), theme::regular(11.5), lbl_col);
        ui.painter().galley(pos2(cx - lg.size().x * 0.5, rect.bottom() - lg.size().y - 1.0), lg, lbl_col);
    }

    changed
}

/// Complete Liner-style Equalizer widget shared between the toolbar popover and Settings › Equalizer.
pub(super) fn liner_eq_panel(app: &mut App, ui: &mut Ui, width: f32) {
    use crate::audio::eq::{self, CustomPreset, LINER_PRESETS, MAX_CUSTOM_PRESETS, PresetCategory};
    let vi = eq_is_vi();

    ui.set_width(width);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

    // 1. Header: Title + Subtitle on left, Reset (when non-flat) + Liner Toggle on right
    let hdr_h = 40.0;
    let (hdr_rect, _) = ui.allocate_exact_size(vec2(width, hdr_h), Sense::hover());
    let title_str = if vi { "Bộ chỉnh âm" } else { "Equalizer" };
    let sub_str = if vi { "Định hình âm thanh theo từng dải tần" } else { "Shape the sound band by band" };
    let tg = ui.painter().layout_no_wrap(title_str.to_owned(), theme::semibold(15.5), theme::text());
    ui.painter().galley(pos2(hdr_rect.left(), hdr_rect.top() + 1.0), tg, theme::text());
    let sg = ui.painter().layout_no_wrap(sub_str.to_owned(), theme::regular(12.0), theme::text_dim());
    ui.painter().galley(pos2(hdr_rect.left(), hdr_rect.top() + 21.0), sg, theme::text_dim());

    let mut toggle_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
        pos2(hdr_rect.right() - 104.0, hdr_rect.top()),
        hdr_rect.max,
    )));
    toggle_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if liner_toggle(ui, &mut app.eq_on, title_str).changed() {
            app.set_eq();
        }
        if !eq::is_flat(&app.eq_gains) {
            ui.add_space(8.0);
            let reset_tip = if vi { "Đưa về phẳng (0 dB)" } else { "Reset to flat (0 dB)" };
            let (rr, rresp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            let rresp = rresp.on_hover_text(reset_tip).on_hover_cursor(egui::CursorIcon::PointingHand);
            let rh = theme::anim_bool(ui.ctx(), rresp.id.with("h"), rresp.hovered(), 0.12);
            if rh > 0.0 {
                ui.painter().circle_filled(rr.center(), 12.0, theme::glass(0.12 * rh));
            }
            widgets::icon_at(ui, rr.center(), icon::HISTORY, 13.5, theme::lerp_color(theme::text_dim(), theme::text(), rh));
            if rresp.clicked() {
                app.eq_gains = [0.0; 10];
                app.set_eq();
            }
        }
    });

    ui.add_space(12.0);

    // 2. Segmented Category Tabs (`Enhance` | `Genres` | `Accents` | `Mine`)
    let tabs_h = 34.0;
    let (tabs_rect, _) = ui.allocate_exact_size(vec2(width, tabs_h), Sense::hover());
    ui.painter().rect_filled(tabs_rect, 10.0, theme::glass(0.055));
    ui.painter().rect_stroke(tabs_rect, 10.0, egui::Stroke::new(1.0, theme::glass(0.08)), egui::StrokeKind::Inside);
    let (active_fill, active_rim, active_fg) = theme::active_tab_colors(ui.ctx());
    let inner_tabs = tabs_rect.shrink(3.0);
    let tab_w = inner_tabs.width() / PresetCategory::ALL.len() as f32;
    let active_idx = PresetCategory::ALL.iter().position(|&c| c == app.eq_tab).unwrap_or(0) as f32;
    let slide_idx = theme::anim_spring_tier(ui.ctx(), ui.scope_id().with("liner-eq-tab-slide"), active_idx, theme::SpringTier::Tap);
    let pill_r = Rect::from_min_size(pos2(inner_tabs.left() + slide_idx * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
    ui.painter().rect_filled(pill_r, 7.0, active_fill);
    ui.painter().rect_stroke(pill_r, 7.0, egui::Stroke::new(1.0, active_rim), egui::StrokeKind::Inside);
    for (idx, cat) in PresetCategory::ALL.into_iter().enumerate() {
        let tr = Rect::from_min_size(pos2(inner_tabs.left() + idx as f32 * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
        let active = app.eq_tab == cat;
        let resp = ui
            .interact(tr, ui.scope_id().with(("liner-eq-tab", idx)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        if !active && h > 0.0 {
            ui.painter().rect_filled(tr, 7.0, theme::glass(0.07 * h));
        }
        let col = if active { active_fg } else { theme::lerp_color(theme::text_dim(), theme::text(), h) };
        let font = if active { theme::semibold(12.5) } else { theme::regular(12.5) };
        let g = ui.painter().layout_no_wrap(cat.label(vi).to_owned(), font, col);
        ui.painter().galley(pos2(tr.center().x - g.size().x * 0.5, tr.center().y - g.size().y * 0.5), g, col);
        if resp.clicked() {
            app.eq_tab = cat;
        }
    }

    ui.add_space(10.0);

    // 3. Preset Grid (3 columns for Enhance/Genres/Accents, custom list + save bar for Mine)
    let gap = 7.0;
    if app.eq_tab == PresetCategory::Mine {
        let mut delete_idx: Option<usize> = None;
        if app.eq_custom_presets.is_empty() {
            let empty_msg = if vi {
                "Chỉnh các dải tần bên dưới rồi lưu lại để dùng sau"
            } else {
                "Tune the bands below and save the curve to reuse it later"
            };
            let (er, _) = ui.allocate_exact_size(vec2(width, 46.0), Sense::hover());
            ui.painter().rect_filled(er, 9.0, theme::glass(0.04));
            let g = ui.painter().layout(empty_msg.to_owned(), theme::regular(12.0), theme::text_faint(), width - 24.0);
            ui.painter().galley(pos2(er.center().x - g.size().x * 0.5, er.center().y - g.size().y * 0.5), g, theme::text_faint());
        } else {
            let cols = 2usize;
            let tile_w = (width - gap) / cols as f32;
            let tile_h = 34.0;
            let rows = app.eq_custom_presets.len().div_ceil(cols);
            let grid_h = rows as f32 * tile_h + (rows.saturating_sub(1)) as f32 * gap;
            let (grect, _) = ui.allocate_exact_size(vec2(width, grid_h), Sense::hover());
            for (idx, preset) in app.eq_custom_presets.clone().iter().enumerate() {
                let r = idx / cols;
                let c = idx % cols;
                let tr = Rect::from_min_size(
                    pos2(grect.left() + c as f32 * (tile_w + gap), grect.top() + r as f32 * (tile_h + gap)),
                    vec2(tile_w, tile_h),
                );
                let del_r = Rect::from_min_max(pos2(tr.right() - 28.0, tr.top() + 3.0), pos2(tr.right() - 4.0, tr.bottom() - 3.0));
                let del_resp = ui
                    .interact(del_r, ui.scope_id().with(("liner-eq-del", &preset.id)), Sense::click())
                    .on_hover_text(if vi { "Xoá bộ chỉnh âm" } else { "Delete preset" })
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let resp = ui
                    .interact(Rect::from_min_max(tr.min, pos2(del_r.left(), tr.bottom())), ui.scope_id().with(("liner-eq-mine", &preset.id)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active = eq::gains_equal(&app.eq_gains, &preset.gains);
                let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
                let fill = if active {
                    theme::with_alpha(APP_ICON_ACCENT, if app.eq_on { 0.28 + 0.08 * h } else { 0.14 + 0.06 * h })
                } else {
                    theme::glass(0.08 + 0.06 * h)
                };
                ui.painter().rect_filled(tr, 8.0, fill);
                let stroke = if active { theme::with_alpha(APP_ICON_ACCENT_HOVER, 0.72) } else { theme::glass(0.08 + 0.06 * h) };
                ui.painter().rect_stroke(tr, 8.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                let text_col = if active { Color32::WHITE } else { theme::lerp_color(theme::text(), Color32::WHITE, h) };
                widgets::text_at_elided(ui, pos2(tr.left() + 10.0, tr.center().y - 7.5), &preset.name, theme::semibold(12.5), text_col, (del_r.left() - tr.left() - 12.0).max(20.0));
                let dh = theme::anim_bool(ui.ctx(), del_resp.id.with("h"), del_resp.hovered(), 0.12);
                let del_col = theme::lerp_color(theme::text_faint(), Color32::from_rgb(255, 108, 114), dh);
                widgets::icon_at(ui, del_r.center(), icon::TRASH_2, 12.5, del_col);
                if resp.clicked() {
                    app.eq_gains = preset.gains;
                    app.eq_on = true;
                    app.set_eq();
                }
                if del_resp.clicked() {
                    delete_idx = Some(idx);
                }
            }
        }
        if let Some(i) = delete_idx
            && i < app.eq_custom_presets.len()
        {
            app.eq_custom_presets.remove(i);
        }

        ui.add_space(8.0);
        // Save current curve inline row
        let full_slots = app.eq_custom_presets.len() >= MAX_CUSTOM_PRESETS;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let save_w = 88.0;
            let input_w = (width - save_w - 6.0).max(100.0);
            let hint = if full_slots {
                if vi { "Đã đạt giới hạn 12 mục" } else { "Preset limit reached" }
            } else if vi {
                "Tên bộ chỉnh..."
            } else {
                "Preset name..."
            };
            ui.add_enabled_ui(!full_slots, |ui| {
                let edit = egui::TextEdit::singleline(&mut app.eq_new_preset_name)
                    .hint_text(hint)
                    .char_limit(24)
                    .desired_width(input_w)
                    .margin(egui::Margin::symmetric(10, 6));
                let eresp = ui.add(edit);
                let can_save = !full_slots && !app.eq_new_preset_name.trim().is_empty();
                let (sr, sresp) = ui.allocate_exact_size(vec2(save_w, 30.0), Sense::click());
                let sresp = if can_save { sresp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { sresp };
                let sh = if can_save { theme::anim_bool(ui.ctx(), sresp.id.with("h"), sresp.hovered(), 0.12) } else { 0.0 };
                let sfill = if can_save {
                    theme::lerp_color(APP_ICON_ACCENT, APP_ICON_ACCENT_HOVER, sh)
                } else {
                    theme::glass(0.08)
                };
                ui.painter().rect_filled(sr, 8.0, sfill);
                let slabel = if vi { "Lưu lại" } else { "Save" };
                let scol = if can_save { Color32::WHITE } else { theme::text_faint() };
                let sg = ui.painter().layout_no_wrap(slabel.to_owned(), theme::semibold(12.5), scol);
                ui.painter().galley(pos2(sr.center().x - sg.size().x * 0.5, sr.center().y - sg.size().y * 0.5), sg, scol);
                let enter = eresp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if can_save && (sresp.clicked() || enter) {
                    let name = app.eq_new_preset_name.trim().to_owned();
                    let id = format!("custom-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
                    app.eq_custom_presets.push(CustomPreset { id, name, gains: app.eq_gains });
                    app.eq_new_preset_name.clear();
                }
            });
        });
    } else {
        let items: Vec<&eq::LinerPreset> = LINER_PRESETS.iter().filter(|p| p.category == app.eq_tab).collect();
        let cols = 3usize;
        let tile_w = (width - gap * (cols - 1) as f32) / cols as f32;
        let tile_h = 34.0;
        let rows = items.len().div_ceil(cols);
        let grid_h = rows as f32 * tile_h + (rows.saturating_sub(1)) as f32 * gap;
        let (grect, _) = ui.allocate_exact_size(vec2(width, grid_h), Sense::hover());

        for (idx, preset) in items.iter().enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            let tr = Rect::from_min_size(
                pos2(grect.left() + c as f32 * (tile_w + gap), grect.top() + r as f32 * (tile_h + gap)),
                vec2(tile_w, tile_h),
            );
            let hint = if vi { preset.hint_vi } else { preset.hint_en };
            let resp = ui
                .interact(tr, ui.scope_id().with(("liner-eq-preset", preset.id)), Sense::click())
                .on_hover_text(hint)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = eq::gains_equal(&app.eq_gains, &preset.gains);
            let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
            let fill = if active {
                theme::with_alpha(APP_ICON_ACCENT, if app.eq_on { 0.30 + 0.08 * h } else { 0.14 + 0.06 * h })
            } else {
                theme::glass(0.08 + 0.06 * h)
            };
            ui.painter().rect_filled(tr, 8.0, fill);
            let stroke = if active {
                theme::with_alpha(APP_ICON_ACCENT_HOVER, if app.eq_on { 0.78 } else { 0.35 })
            } else {
                theme::glass(0.07 + 0.06 * h)
            };
            ui.painter().rect_stroke(tr, 8.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
            let col = if active { Color32::WHITE } else { theme::lerp_color(theme::with_alpha(theme::text(), 0.88), Color32::WHITE, h) };
            let g = ui.painter().layout_no_wrap(preset.name.to_owned(), theme::semibold(12.5), col);
            ui.painter().galley(pos2(tr.center().x - g.size().x * 0.5, tr.center().y - g.size().y * 0.5), g, col);
            if resp.clicked() {
                app.eq_gains = preset.gains;
                app.eq_on = true;
                app.set_eq();
            }
        }
    }

    ui.add_space(14.0);

    // 4. 10-Band Vertical Liner Sliders (`32 .. 16k`)
    if liner_eq_bands(ui, &mut app.eq_gains, app.eq_on, width) {
        if !app.eq_on {
            app.eq_on = true;
        }
        app.set_eq();
    }
}

/// Liner-style AI Sound Enhancer popover panel (4-stage Hi-Res DSP control).
pub(super) fn ai_sound_panel(app: &mut App, ui: &mut Ui, width: f32) {
    use crate::audio::ai_sound::{AiSoundMode, DEFAULT_INTENSITY};
    let vi = eq_is_vi();
    let before = app.ai_sound;

    ui.set_width(width);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

    // 1. Header: Row 1 = "AI Sound" + Hi-Res badge (left) & Liner toggle (right);
    //            Row 2 = Subtitle below (full width, zero overlap with toggle).
    let sub_str = if vi {
        "Tái tạo độ thoáng & chi tiết âm thanh thời gian thực"
    } else {
        "Real-time Hi-Res clarity & harmonic restoration"
    };
    let toggle_col_w = 56.0;
    let tg = ui.painter().layout_no_wrap("AI Sound".to_owned(), theme::semibold(15.5), theme::text());
    let title_w = tg.size().x;
    let sg = ui.painter().layout(sub_str.to_owned(), theme::regular(11.5), theme::text_dim(), width);
    let sub_y = 28.0;
    let hdr_h = (sub_y + sg.size().y + 2.0).max(46.0);
    let (hdr_rect, _) = ui.allocate_exact_size(vec2(width, hdr_h), Sense::hover());
    ui.painter().galley(pos2(hdr_rect.left(), hdr_rect.top() + 3.0), tg, theme::text());

    // Subtle Hi-Res pill badge next to title (glows softly when enabled)
    let badge_rect = Rect::from_min_size(pos2(hdr_rect.left() + title_w + 8.0, hdr_rect.top() + 4.0), vec2(46.0, 17.0));
    let badge_fill = if app.ai_sound.enabled {
        theme::with_alpha(APP_ICON_ACCENT, 0.28)
    } else {
        theme::glass(0.08)
    };
    let badge_stroke = if app.ai_sound.enabled {
        theme::with_alpha(APP_ICON_ACCENT_HOVER, 0.72)
    } else {
        theme::glass(0.10)
    };
    ui.painter().rect_filled(badge_rect, 8.5, badge_fill);
    ui.painter().rect_stroke(badge_rect, 8.5, egui::Stroke::new(1.0, badge_stroke), egui::StrokeKind::Inside);
    let badge_col = if app.ai_sound.enabled { Color32::WHITE } else { theme::text_faint() };
    let bg = ui.painter().layout_no_wrap("HI-RES".to_owned(), theme::semibold(9.5), badge_col);
    ui.painter().galley(pos2(badge_rect.center().x - bg.size().x * 0.5, badge_rect.center().y - bg.size().y * 0.5), bg, badge_col);

    ui.painter().galley(pos2(hdr_rect.left(), hdr_rect.top() + sub_y), sg, theme::text_dim());

    let mut toggle_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
        pos2(hdr_rect.right() - toggle_col_w, hdr_rect.top()),
        pos2(hdr_rect.right(), hdr_rect.top() + 24.0),
    )));
    toggle_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        liner_toggle(ui, &mut app.ai_sound.enabled, "AI Sound");
    });

    ui.add_space(12.0);

    // 2. Mode Segmented Tabs (`Cân bằng` | `Rõ lời` | `Trầm ấm`)
    let tabs_h = 34.0;
    let (tabs_rect, _) = ui.allocate_exact_size(vec2(width, tabs_h), Sense::hover());
    ui.painter().rect_filled(tabs_rect, 10.0, theme::glass(0.055));
    ui.painter().rect_stroke(tabs_rect, 10.0, egui::Stroke::new(1.0, theme::glass(0.08)), egui::StrokeKind::Inside);
    let (active_fill, active_rim, active_fg) = theme::active_tab_colors(ui.ctx());
    let inner_tabs = tabs_rect.shrink(3.0);
    let tab_w = inner_tabs.width() / AiSoundMode::ALL.len() as f32;
    let active_idx = AiSoundMode::ALL.iter().position(|&m| m == app.ai_sound.mode).unwrap_or(0) as f32;
    let slide_idx = theme::anim_spring_tier(ui.ctx(), ui.scope_id().with("ai-sound-tab-slide"), active_idx, theme::SpringTier::Tap);
    let pill_r = Rect::from_min_size(pos2(inner_tabs.left() + slide_idx * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
    let pill_fill = if app.ai_sound.enabled { active_fill } else { theme::glass(0.15) };
    let pill_stroke = if app.ai_sound.enabled { active_rim } else { theme::glass(0.14) };
    ui.painter().rect_filled(pill_r, 7.0, pill_fill);
    ui.painter().rect_stroke(pill_r, 7.0, egui::Stroke::new(1.0, pill_stroke), egui::StrokeKind::Inside);
    for (idx, mode) in AiSoundMode::ALL.into_iter().enumerate() {
        let tr = Rect::from_min_size(pos2(inner_tabs.left() + idx as f32 * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
        let active = app.ai_sound.mode == mode;
        let resp = ui
            .interact(tr, ui.scope_id().with(("ai-sound-mode", idx)), Sense::click())
            .on_hover_text(mode.desc(vi))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        if !active && h > 0.0 {
            ui.painter().rect_filled(tr, 7.0, theme::glass(0.07 * h));
        }
        let col = if active {
            if app.ai_sound.enabled { active_fg } else { Color32::WHITE }
        } else {
            theme::lerp_color(theme::text_dim(), theme::text(), h)
        };
        let font = if active { theme::semibold(12.5) } else { theme::regular(12.5) };
        let g = ui.painter().layout_no_wrap(mode.label(vi).to_owned(), font, col);
        ui.painter().galley(pos2(tr.center().x - g.size().x * 0.5, tr.center().y - g.size().y * 0.5), g, col);
        if resp.clicked() {
            app.ai_sound.mode = mode;
            app.ai_sound.enabled = true;
        }
    }

    ui.add_space(7.0);
    let desc_g = ui.painter().layout(app.ai_sound.mode.desc(vi).to_owned(), theme::regular(11.5), theme::text_faint(), width);
    let (dr, _) = ui.allocate_exact_size(vec2(width, desc_g.size().y), Sense::hover());
    ui.painter().galley(dr.min, desc_g, theme::text_faint());

    ui.add_space(12.0);

    // 3. Intensity Slider (`0%` – `100%`, default `70%`, double-click to reset)
    let lbl_h = 18.0;
    let (lr, _) = ui.allocate_exact_size(vec2(width, lbl_h), Sense::hover());
    let int_lbl = if vi { "Cường độ tái tạo" } else { "Enhancement intensity" };
    let lg = ui.painter().layout_no_wrap(int_lbl.to_owned(), theme::semibold(12.5), theme::text());
    ui.painter().galley(pos2(lr.left(), lr.top()), lg, theme::text());
    let pct = (app.ai_sound.intensity.clamp(0.0, 1.0) * 100.0).round() as u32;
    let pg = ui.painter().layout_no_wrap(format!("{pct}%"), theme::semibold(12.5), if app.ai_sound.enabled { Color32::WHITE } else { theme::text_dim() });
    ui.painter().galley(pos2(lr.right() - pg.size().x, lr.top()), pg, if app.ai_sound.enabled { Color32::WHITE } else { theme::text_dim() });

    ui.add_space(6.0);
    let slider_h = 24.0;
    let (srect, sresp) = ui.allocate_exact_size(vec2(width, slider_h), Sense::click_and_drag());
    let sresp = sresp
        .on_hover_text(if vi { "Kéo để chỉnh cường độ · Nhấp đúp về 70%" } else { "Drag to adjust · Double-click for 70%" })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let track_l = srect.left() + 7.0;
    let track_r = srect.right() - 7.0;
    if sresp.double_clicked() {
        app.ai_sound.intensity = DEFAULT_INTENSITY;
    } else if (sresp.dragged() || sresp.clicked())
        && let Some(p) = sresp.interact_pointer_pos()
    {
        let v = ((p.x - track_l) / (track_r - track_l).max(1.0)).clamp(0.0, 1.0);
        app.ai_sound.intensity = (v * 100.0).round() / 100.0;
        if !app.ai_sound.enabled {
            app.ai_sound.enabled = true;
        }
    }
    let sh = theme::anim_bool(ui.ctx(), sresp.id.with("h"), sresp.hovered() || sresp.dragged(), 0.12);
    let frac = app.ai_sound.intensity.clamp(0.0, 1.0);
    let cy = srect.center().y;
    let thumb_x = egui::lerp(track_l..=track_r, frac);
    widgets::paint_unified_slider(ui.painter(), track_l, track_r, cy, track_l, thumb_x, sh, app.accent_color(), app.ai_sound.enabled, false);

    ui.add_space(10.0);

    // 4. Compact Studio Mastering DSP pipeline pills
    let stages = ["Dyn EQ", "Transient", "DSEE", "LR4 M/S", "-0.5 dB"];
    let gap = 4.0;
    let chip_w = (width - gap * (stages.len() - 1) as f32) / stages.len() as f32;
    let (cr, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    for (idx, lbl) in stages.iter().enumerate() {
        let r = Rect::from_min_size(pos2(cr.left() + idx as f32 * (chip_w + gap), cr.top()), vec2(chip_w, 22.0));
        let fill = if app.ai_sound.enabled {
            theme::with_alpha(APP_ICON_ACCENT, 0.14)
        } else {
            theme::glass(0.05)
        };
        let stroke = if app.ai_sound.enabled {
            theme::with_alpha(APP_ICON_ACCENT_HOVER, 0.34)
        } else {
            theme::glass(0.07)
        };
        ui.painter().rect_filled(r, 6.0, fill);
        ui.painter().rect_stroke(r, 6.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let col = if app.ai_sound.enabled { theme::with_alpha(Color32::WHITE, 0.88) } else { theme::text_faint() };
        let g = ui.painter().layout_no_wrap((*lbl).to_owned(), theme::regular(9.5), col);
        ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.center().y - g.size().y * 0.5), g, col);
    }

    if app.ai_sound != before {
        app.sync_ai_sound();
    }
}

/// Apple Music Sing-style popover opened from the Sing button right beside Lyrics in the player bar:
/// real-time vocal volume slider (`0%` pure karaoke → `100%` full vocal), quick presets, and mode selector.
pub(super) fn sing_panel(app: &mut App, ui: &mut Ui, width: f32) {
    use crate::audio::sing::{DEFAULT_VOCAL_LEVEL, SingMode};
    let vi = eq_is_vi();
    let before = app.sing;
    let accent = theme::legible_accent(app.accent_color());

    ui.set_width(width);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

    // 1. Header: Sing icon + "Muziz Sing" + KARAOKE pill + Liner toggle switch + subtitle.
    let sub_str = if vi {
        "Tách giọng ca sĩ thời gian thực · Giữ nguyên Bass & Stereo"
    } else {
        "Real-time vocal attenuation · Preserves Bass & Stereo"
    };
    let toggle_col_w = 56.0;
    let tg = ui.painter().layout_no_wrap("Muziz Sing".to_owned(), theme::semibold(15.5), theme::text());
    let title_w = tg.size().x;
    let sg = ui.painter().layout(sub_str.to_owned(), theme::regular(11.5), theme::text_dim(), width);
    let sub_y = 28.0;
    let hdr_h = (sub_y + sg.size().y + 2.0).max(46.0);
    let (hdr_rect, _) = ui.allocate_exact_size(vec2(width, hdr_h), Sense::hover());

    super::svg_icon::solar::paint_sing(
        ui,
        pos2(hdr_rect.left() + 10.0, hdr_rect.top() + 12.0),
        17.0,
        app.sing.enabled,
        if app.sing.enabled { accent } else { theme::text_dim() },
    );
    let title_x = hdr_rect.left() + 25.0;
    ui.painter().galley(pos2(title_x, hdr_rect.top() + 3.0), tg, theme::text());

    let badge_rect = Rect::from_min_size(pos2(title_x + title_w + 8.0, hdr_rect.top() + 4.0), vec2(58.0, 17.0));
    let badge_fill = if app.sing.enabled {
        theme::with_alpha(accent, 0.24)
    } else {
        theme::glass(0.08)
    };
    let badge_stroke = if app.sing.enabled {
        theme::with_alpha(accent, 0.65)
    } else {
        theme::glass(0.10)
    };
    ui.painter().rect_filled(badge_rect, 8.5, badge_fill);
    ui.painter().rect_stroke(badge_rect, 8.5, egui::Stroke::new(1.0, badge_stroke), egui::StrokeKind::Inside);
    let badge_col = if app.sing.enabled { Color32::WHITE } else { theme::text_faint() };
    let bg = ui.painter().layout_no_wrap("KARAOKE".to_owned(), theme::semibold(9.0), badge_col);
    ui.painter().galley(pos2(badge_rect.center().x - bg.size().x * 0.5, badge_rect.center().y - bg.size().y * 0.5), bg, badge_col);

    ui.painter().galley(pos2(hdr_rect.left(), hdr_rect.top() + sub_y), sg, theme::text_dim());

    let mut toggle_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
        pos2(hdr_rect.right() - toggle_col_w, hdr_rect.top()),
        pos2(hdr_rect.right(), hdr_rect.top() + 24.0),
    )));
    toggle_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if liner_toggle(ui, &mut app.sing.enabled, "Muziz Sing").changed()
            && app.sing.enabled
            && app.sing.vocal_level >= 0.98
        {
            app.sing.vocal_level = DEFAULT_VOCAL_LEVEL;
        }
    });

    ui.add_space(14.0);

    // 2. Apple Music Sing Vocal Volume Slider (`0%` pure instrumental → `100%` original vocal)
    let pct = (app.sing.vocal_level.clamp(0.0, 1.0) * 100.0).round() as u32;
    let state_tag = if !app.sing.enabled {
        if vi { "Tắt".to_owned() } else { "Off".to_owned() }
    } else if pct <= 5 {
        if vi { format!("{pct}% · Không lời") } else { format!("{pct}% · Instrumental") }
    } else if pct <= 30 {
        if vi { format!("{pct}% · Dẫn giọng") } else { format!("{pct}% · Guide vocal") }
    } else if pct >= 98 {
        if vi { "100% · Nguyên bản".to_owned() } else { "100% · Original".to_owned() }
    } else {
        format!("{pct}%")
    };

    let (lr, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    let vocal_lbl = if vi { "Âm lượng giọng ca sĩ" } else { "Vocal volume" };
    let lg = ui.painter().layout_no_wrap(vocal_lbl.to_owned(), theme::semibold(12.5), theme::text());
    ui.painter().galley(pos2(lr.left(), lr.top()), lg, theme::text());
    let pct_col = if app.sing.enabled { accent } else { theme::text_dim() };
    let pg = ui.painter().layout_no_wrap(state_tag, theme::semibold(12.0), pct_col);
    ui.painter().galley(pos2(lr.right() - pg.size().x, lr.top()), pg, pct_col);

    ui.add_space(8.0);
    let slider_h = 26.0;
    let (srect, sresp) = ui.allocate_exact_size(vec2(width, slider_h), Sense::click_and_drag());
    let sresp = sresp
        .on_hover_text(if vi { "Kéo để chỉnh âm lượng giọng ca sĩ · Nhấp đúp về 15%" } else { "Drag to adjust vocal level · Double-click for 15%" })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let track_l = srect.left() + 8.0;
    let track_r = srect.right() - 8.0;
    if sresp.double_clicked() {
        app.sing.vocal_level = DEFAULT_VOCAL_LEVEL;
        app.sing.enabled = true;
    } else if (sresp.dragged() || sresp.clicked())
        && let Some(p) = sresp.interact_pointer_pos()
    {
        let v = ((p.x - track_l) / (track_r - track_l).max(1.0)).clamp(0.0, 1.0);
        app.sing.vocal_level = (v * 100.0).round() / 100.0;
        if !app.sing.enabled {
            app.sing.enabled = true;
        }
    }
    let sh = theme::anim_bool(ui.ctx(), sresp.id.with("h"), sresp.hovered() || sresp.dragged(), 0.12);
    let frac = if app.sing.enabled { app.sing.vocal_level.clamp(0.0, 1.0) } else { 1.0 };
    let cy = srect.center().y;
    let thumb_x = egui::lerp(track_l..=track_r, frac);
    widgets::paint_unified_slider(ui.painter(), track_l, track_r, cy, track_l, thumb_x, sh, app.accent_color(), app.sing.enabled, false);

    ui.add_space(10.0);

    // 3. One-tap Karaoke vocal level presets (`Không lời 0%` | `Dẫn giọng 15%` | `Nhẹ 45%`)
    let presets: [(&str, f32); 3] = if vi {
        [("Không lời · 0%", 0.0), ("Dẫn giọng · 15%", 0.15), ("Nhẹ · 45%", 0.45)]
    } else {
        [("No Vocal · 0%", 0.0), ("Guide · 15%", 0.15), ("Light · 45%", 0.45)]
    };
    let gap = 6.0;
    let chip_w = (width - gap * (presets.len() - 1) as f32) / presets.len() as f32;
    let (pr, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let (active_fill, active_rim, active_fg) = theme::active_tab_colors(ui.ctx());
    for (idx, (lbl, lvl)) in presets.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(pr.left() + idx as f32 * (chip_w + gap), pr.top()), vec2(chip_w, 28.0));
        let active = app.sing.enabled && (app.sing.vocal_level - lvl).abs() < 0.03;
        let resp = ui
            .interact(r, ui.scope_id().with(("sing-preset", idx)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        let fill = if active { active_fill } else { theme::glass(0.06 + 0.06 * h) };
        let stroke = if active { active_rim } else { theme::glass(0.09) };
        ui.painter().rect_filled(r, 8.0, fill);
        ui.painter().rect_stroke(r, 8.0, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let col = if active { active_fg } else { theme::lerp_color(theme::text_dim(), theme::text(), h) };
        let g = ui.painter().layout_no_wrap(lbl.to_owned(), if active { theme::semibold(11.5) } else { theme::regular(11.5) }, col);
        ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.center().y - g.size().y * 0.5), g, col);
        if resp.clicked() {
            app.sing.vocal_level = lvl;
            app.sing.enabled = true;
        }
    }

    ui.add_space(12.0);

    // 4. Separation Mode Segmented Tabs (`Karaoke chuẩn` | `Giữ bè êm dịu`)
    let tabs_h = 32.0;
    let (tabs_rect, _) = ui.allocate_exact_size(vec2(width, tabs_h), Sense::hover());
    ui.painter().rect_filled(tabs_rect, 10.0, theme::glass(0.055));
    ui.painter().rect_stroke(tabs_rect, 10.0, egui::Stroke::new(1.0, theme::glass(0.08)), egui::StrokeKind::Inside);
    let inner_tabs = tabs_rect.shrink(3.0);
    let tab_w = inner_tabs.width() / SingMode::ALL.len() as f32;
    let active_idx = SingMode::ALL.iter().position(|&m| m == app.sing.mode).unwrap_or(0) as f32;
    let slide_idx = theme::anim_spring_tier(ui.ctx(), ui.scope_id().with("sing-mode-slide"), active_idx, theme::SpringTier::Tap);
    let pill_r = Rect::from_min_size(pos2(inner_tabs.left() + slide_idx * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
    let pill_fill = if app.sing.enabled { active_fill } else { theme::glass(0.15) };
    let pill_stroke = if app.sing.enabled { active_rim } else { theme::glass(0.14) };
    ui.painter().rect_filled(pill_r, 7.0, pill_fill);
    ui.painter().rect_stroke(pill_r, 7.0, egui::Stroke::new(1.0, pill_stroke), egui::StrokeKind::Inside);
    for (idx, mode) in SingMode::ALL.into_iter().enumerate() {
        let tr = Rect::from_min_size(pos2(inner_tabs.left() + idx as f32 * tab_w, inner_tabs.top()), vec2(tab_w, inner_tabs.height()));
        let active = app.sing.mode == mode;
        let resp = ui
            .interact(tr, ui.scope_id().with(("sing-mode", idx)), Sense::click())
            .on_hover_text(mode.desc(vi))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        if !active && h > 0.0 {
            ui.painter().rect_filled(tr, 7.0, theme::glass(0.07 * h));
        }
        let col = if active {
            if app.sing.enabled { active_fg } else { Color32::WHITE }
        } else {
            theme::lerp_color(theme::text_dim(), theme::text(), h)
        };
        let font = if active { theme::semibold(12.0) } else { theme::regular(12.0) };
        let g = ui.painter().layout_no_wrap(mode.label(vi).to_owned(), font, col);
        ui.painter().galley(pos2(tr.center().x - g.size().x * 0.5, tr.center().y - g.size().y * 0.5), g, col);
        if resp.clicked() {
            app.sing.mode = mode;
            app.sing.enabled = true;
        }
    }

    ui.add_space(7.0);
    let desc_g = ui.painter().layout(app.sing.mode.desc(vi).to_owned(), theme::regular(11.5), theme::text_faint(), width);
    let (dr, _) = ui.allocate_exact_size(vec2(width, desc_g.size().y), Sense::hover());
    ui.painter().galley(dr.min, desc_g, theme::text_faint());

    if app.sing != before {
        if app.sing.enabled && app.stereo.mono {
            app.stereo.mono = false;
            app.audio.set_stereo(app.stereo);
        }
        app.sync_sing();
    }
}

/// Settings › Playback › Equalizer (styled identically to Liner's 10-band Equalizer).
fn settings_equalizer(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-equalizer"), None, None, |ui| {
        if filter_show(ui, tr!("settings-equalizer-search-words")) {
            let panel_w = ui.available_width().max(320.0);
            ui.add_space(10.0);
            ui.scope(|ui| {
                liner_eq_panel(app, ui, panel_w);
            });
            ui.add_space(14.0);
            divider(ui);
        }
        setting_row(ui, tr!("settings-prevent-clipping"), Some(tr!("settings-prevent-clipping-desc")), |ui| {
            if toggle(ui, &mut app.eq_no_clip, tr!("settings-prevent-clipping")).changed() {
                app.set_eq();
            }
        });
    });
}

fn settings_tempo(app: &mut App, ui: &mut Ui) {
    settings_section(ui, tr!("settings-playback-speed"), None, None, |ui| {
        setting_row(ui, tr!("settings-playback-speed"), Some(tr!("settings-playback-speed-desc")), |ui| {
            toggle(ui, &mut app.tempo_on, tr!("settings-playback-speed"));
        });
        ui.add_enabled_ui(app.tempo_on, |ui| {
            use crate::audio::tempo::{MAX_SPEED, MIN_SPEED};
            divider(ui);
            setting_row_wide(ui, tr!("settings-speed"), None, SLIDER_W, |ui| {
                step_slider(ui, &mut app.speed, (MIN_SPEED, MAX_SPEED, 0.05), Some(1.0), times, tr!("settings-speed"));
            });
            divider(ui);
            setting_row(ui, tr!("settings-keep-pitch"), Some(tr!("settings-keep-pitch-desc")), |ui| {
                toggle(ui, &mut app.keep_pitch, tr!("settings-keep-pitch"));
            });
            divider(ui);
            setting_row_wide(ui, tr!("settings-transpose"), Some(tr!("settings-transpose-desc")), SLIDER_W, |ui| {
                let mut v = app.transpose as f32;
                let max = crate::audio::tempo::MAX_SEMITONES as f32;
                step_slider(ui, &mut v, (-max, max, 1.0), Some(0.0), |v| semitones(v.round() as i32), tr!("settings-transpose"));
                app.transpose = v.round() as i32;
            });
            divider(ui);
            setting_row_wide(ui, tr!("settings-reverb"), Some(tr!("settings-reverb-desc")), SLIDER_W, |ui| {
                let mut v = app.reverb as f32;
                step_slider(ui, &mut v, (0.0, 100.0, 5.0), Some(0.0), |v| reverb_amount(v.round() as u8), tr!("settings-reverb"));
                app.reverb = v.round() as u8;
            });
            divider(ui);
            setting_row(ui, tr!("settings-reverb-room-size"), None, |ui| {
                let btn = dropdown_button(ui, app.reverb_room.label(), 120.0, tr!("settings-reverb-room-size"));
                widgets::menu_popup(&btn).show(|ui| {
                    widgets::menu_body(ui, 120.0);
                    for room in crate::audio::reverb::RoomSize::ALL {
                        if option_row(ui, room.label(), room == app.reverb_room).clicked() {
                            app.reverb_room = room;
                            ui.close();
                        }
                    }
                });
            });
        });
    });
}

/// A speed as it's shown: 1×, 1.5×, 1.25×.
pub(super) fn times(v: f32) -> String {
    format!("{}×", (v * 100.0).round() / 100.0)
}

/// A reverb amount as it's shown: Off, 40%.
pub(super) fn reverb_amount(n: u8) -> String {
    if n == 0 { tr!("ui-off").to_owned() } else { format!("{n}%") }
}

/// A transpose as it's shown: 0, +2, −3.
pub(super) fn semitones(n: i32) -> String {
    match n {
        0 => "0".to_owned(),
        n if n > 0 => format!("+{n}"),
        n => format!("\u{2212}{}", -n),
    }
}

/// Volume normalization's description: what the levels do, and what it does to the song playing.
fn normalization_desc(app: &App) -> String {
    use crate::audio::Normalize;
    let what = match app.normalize {
        Normalize::Off => return tr!("settings-normalization-off-desc").to_owned(),
        Normalize::Normal => tr!("settings-normalization-normal-desc"),
        Normalize::Quiet => tr!("settings-normalization-quiet-desc"),
    };
    match (app.current().is_some(), super::shell::normalization_note(app)) {
        (true, Some(note)) => format!("{what} {note}"),
        _ => what.to_owned(),
    }
}

/// Settings › Sound: crossfeed, mono and balance.
fn stereo_settings(app: &mut App, ui: &mut Ui) {
    use crate::audio::stereo::Crossfeed;
    let before = app.stereo;
    // Nothing for it to do on mono: it's off (and shown off) until then.
    ui.add_enabled_ui(!app.stereo.mono, |ui| {
        setting_row(ui, tr!("settings-headphone-crossfeed"), Some(tr!("settings-headphone-crossfeed-desc")), |ui| {
            let shown = if app.stereo.mono { Crossfeed::Off } else { app.stereo.crossfeed };
            let btn = dropdown_button(ui, shown.label(), 120.0, tr!("settings-headphone-crossfeed"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 120.0);
                for c in Crossfeed::ALL {
                    if option_row(ui, c.label(), c == app.stereo.crossfeed).clicked() {
                        app.stereo.crossfeed = c;
                        ui.close();
                    }
                }
            });
        });
    });
    divider(ui);
    setting_row(ui, tr!("settings-mono-audio"), Some(tr!("settings-mono-audio-desc")), |ui| {
        toggle(ui, &mut app.stereo.mono, tr!("settings-mono-audio"));
    });
    divider(ui);
    setting_row_wide(ui, tr!("settings-balance"), Some(tr!("settings-balance-desc")), SLIDER_W, |ui| {
        let mut b = app.stereo.balance as f32;
        let side = |v: f32| match v {
            0.0 => tr!("settings-centre").to_owned(),
            v if v < 0.0 => format!("L {}", -v),
            v => format!("R {v}"),
        };
        if step_slider(ui, &mut b, (-100.0, 100.0, 5.0), Some(0.0), side, tr!("settings-balance")).changed() {
            app.stereo.balance = b as i8;
        }
    });
    if app.stereo != before {
        app.audio.set_stereo(app.stereo);
        app.sync_spatial();
        app.sync_sing();
    }
    divider(ui);
    let spatial_before = app.spatial;
    ui.add_enabled_ui(!app.stereo.mono, |ui| {
        setting_row(ui, tr!("settings-spatial-audio"), Some(tr!("settings-spatial-audio-desc")), |ui| {
            let mut on = !app.stereo.mono && app.spatial.enabled;
            if toggle(ui, &mut on, tr!("settings-spatial-audio")).changed() {
                app.spatial.enabled = on;
            }
        });
        divider(ui);
        setting_row(ui, tr!("settings-spatial-mode"), Some(tr!("settings-spatial-mode-desc")), |ui| {
            let btn = dropdown_button(ui, app.spatial.mode.label(), 180.0, tr!("settings-spatial-mode"));
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 180.0);
                for mode in crate::audio::spatial::SpatialMode::ALL {
                    if option_row(ui, mode.label(), mode == app.spatial.mode).clicked() {
                        app.spatial.mode = mode;
                        ui.close();
                    }
                }
            });
        });
    });
    if app.spatial != spatial_before {
        app.sync_spatial();
    }
    divider(ui);
    let vi = eq_is_vi();
    let ai_before = app.ai_sound;
    let ai_title = "AI Sound";
    let ai_desc = if vi {
        "Tái tạo âm thanh chuẩn Hi-Res 6 tầng thời gian thực: Dynamic EQ thích ứng · Phục hồi Transient · DSEE Harmonic Exciter chống chói · Phân tần LR4 M/S · True-Peak Limiter 4× (-0.5 dB)."
    } else {
        "Real-time 6-stage Hi-Res mastering engine: Adaptive Dynamic EQ · Micro-Transient Shaper · Dual-Band DSEE Exciter with Sibilance Guard · 3-Band LR4 M/S · 4× True-Peak Lookahead Limiter (-0.5 dB)."
    };
    setting_row(ui, ai_title, Some(ai_desc), |ui| {
        toggle(ui, &mut app.ai_sound.enabled, ai_title);
    });
    ui.add_enabled_ui(app.ai_sound.enabled, |ui| {
        divider(ui);
        let mode_title = if vi { "Chế độ AI Sound" } else { "AI Sound mode" };
        setting_row(ui, mode_title, Some(app.ai_sound.mode.desc(vi)), |ui| {
            let btn = dropdown_button(ui, app.ai_sound.mode.label(vi), 180.0, mode_title);
            widgets::menu_popup(&btn).show(|ui| {
                widgets::menu_body(ui, 180.0);
                for mode in crate::audio::ai_sound::AiSoundMode::ALL {
                    if option_row(ui, mode.label(vi), mode == app.ai_sound.mode).clicked() {
                        app.ai_sound.mode = mode;
                        ui.close();
                    }
                }
            });
        });
        divider(ui);
        let int_title = if vi { "Cường độ AI Sound" } else { "AI Sound intensity" };
        let int_desc = if vi {
            "Điều chỉnh mượt mức độ tác động của cả 6 tầng xử lý Hi-Res (mặc định 70%)."
        } else {
            "Smoothly scales all 6 real-time Hi-Res mastering stages (default 70%)."
        };
        setting_row_wide(ui, int_title, Some(int_desc), SLIDER_W, |ui| {
            let mut pct = (app.ai_sound.intensity * 100.0).round();
            if step_slider(ui, &mut pct, (0.0, 100.0, 5.0), Some(70.0), |v| format!("{}%", v.round() as u32), int_title).changed() {
                app.ai_sound.intensity = (pct / 100.0).clamp(0.0, 1.0);
            }
        });
    });
    if app.ai_sound != ai_before {
        app.sync_ai_sound();
    }
}

/// A dropdown's closed state: macOS pop-up button with stacked chevrons in Settings,
/// or standard glass pill elsewhere.
pub(super) fn dropdown_button(ui: &mut Ui, value: &str, width: f32, name: &str) -> egui::Response {
    if in_settings_ui() {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
        let resp = widgets::named(resp, name).on_hover_cursor(egui::CursorIcon::PointingHand);
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || open, 0.12);
        let light = theme::light();
        let fill = if light {
            Color32::from_rgba_unmultiplied(255, 255, 255, (238.0 + 17.0 * h) as u8)
        } else {
            theme::lerp_color(LINER_CONTROL, LINER_CONTROL_HOVER, h)
        };
        let rim = if light { Color32::from_black_alpha(26) } else { Color32::from_rgba_unmultiplied(255, 255, 255, (20.0 + 16.0 * h) as u8) };
        ui.painter().rect_filled(rect, 9.0, fill);
        ui.painter().rect_stroke(rect, 9.0, egui::Stroke::new(1.0, rim), egui::StrokeKind::Inside);
        widgets::text_at(ui, pos2(rect.left() + 12.0, rect.center().y - 8.0), value, theme::regular(13.0), theme::text(), rect.width() - 32.0);
        let cx = rect.right() - 13.0;
        let chev_col = theme::lerp_color(theme::text_dim(), theme::text(), h);
        widgets::icon_at(ui, pos2(cx, rect.center().y - 3.5), theme::icon::CHEVRON_UP, 9.5, chev_col);
        widgets::icon_at(ui, pos2(cx, rect.center().y + 3.5), theme::icon::CHEVRON_DOWN, 9.5, chev_col);
        return resp;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    let resp = widgets::named(resp, name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || open, 0.12);
    ui.painter().rect_filled(rect, theme::corner(10.0), theme::glass(0.08 + 0.05 * h));
    widgets::text_at(ui, pos2(rect.left() + 14.0, rect.center().y - 9.0), value, theme::regular(14.0), theme::text(), rect.width() - 44.0);
    let glyph = if open { theme::icon::CHEVRON_UP } else { theme::icon::CHEVRON_DOWN };
    widgets::icon_at(ui, pos2(rect.right() - 18.0, rect.center().y), glyph, 15.0, theme::lerp_color(theme::text_dim(), theme::text(), h));
    resp
}

/// A dropdown list that scrolls past `max_height`. While it does, rows stop short of a
/// thin scrollbar instead of running under it.
fn dropdown_list(ui: &mut Ui, max_height: f32, add: impl FnOnce(&mut Ui)) {
    let key = ui.scope_id().with("overflows");
    let overflows = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.bar_width = 6.0;
    let gutter = scroll.bar_width + scroll.bar_outer_margin + 2.0;
    let out = egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
        if overflows {
            ui.set_max_width(ui.available_width() - gutter);
        }
        add(ui);
    });
    ui.data_mut(|d| d.insert_temp(key, out.content_size.y > out.inner_rect.height() + 0.5));
}

/// A dropdown option: hover glass, and a check on the chosen one.
pub(super) fn option_row(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    option_row_marked(ui, label, None, selected)
}

/// Subtle row fill for dropdown items: crisp Liner highlight in Settings, theme glass elsewhere.
fn settings_option_fill(mac: bool, selected: bool, hover: f32) -> Color32 {
    if !mac {
        return theme::glass(0.05 * selected as u8 as f32 + 0.08 * hover);
    }
    let a = ((if selected { 0.07 } else { 0.0 } + 0.10 * hover) * 255.0).round() as u8;
    if theme::light() { Color32::from_black_alpha(a) } else { Color32::from_white_alpha(a) }
}

/// Minimal crisp vector checkmark (`✓`) for Settings dropdown rows, replacing the heavy
/// filled-square checkbox icon.
fn paint_settings_check(ui: &Ui, center: egui::Pos2, color: Color32) {
    let pts = vec![
        center + vec2(-4.5, 0.2),
        center + vec2(-1.4, 3.3),
        center + vec2(4.6, -3.4),
    ];
    ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.75, color)));
}

/// An option with an icon before it.
fn option_row_marked(ui: &mut Ui, label: &str, mark: Option<char>, selected: bool) -> egui::Response {
    let mac = in_settings_ui();
    let font = if mac {
        if selected { theme::semibold(13.0) } else { theme::regular(13.0) }
    } else if selected {
        theme::semibold(14.0)
    } else {
        theme::regular(14.0)
    };
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), theme::text()).size().x;
    let pad_l = if mark.is_some() { 38.0 } else { 12.0 };
    let need = (text_w + pad_l + 34.0).min(440.0);
    widgets::record_menu_width(ui, need);
    let row_h = if mac { 30.0 } else { 34.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(if ui.is_sizing_pass() { need } else { 0.0 }), row_h), Sense::click());
    let resp = widgets::named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    if h > 0.0 || selected {
        let radius = if mac { 7.0 } else { theme::menu_item_radius() };
        ui.painter().rect_filled(rect, radius, settings_option_fill(mac, selected, h));
    }
    let mut x = rect.left() + 12.0;
    if let Some(m) = mark {
        widgets::icon_at(ui, pos2(x + 8.0, rect.center().y), m, 15.0, theme::text_dim());
        x += 26.0;
    }
    let text_y = rect.center().y - if mac { 8.0 } else { 9.0 };
    widgets::text_at(ui, pos2(x, text_y), label, font, theme::text(), (rect.right() - 32.0 - x).max(12.0));
    if selected {
        let mark_pos = pos2(rect.right() - 15.0, rect.center().y);
        if mac {
            paint_settings_check(ui, mark_pos, theme::text());
        } else {
            widgets::icon_at(ui, mark_pos, theme::icon::CHECK, 15.0, theme::text());
        }
    }
    resp
}

/// 12345 -> "12,345".
pub(super) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Small heading above a settings card, with an optional value on the right.
pub(super) fn section_label(ui: &mut Ui, title: &str, value: Option<&str>) {
    if in_settings_ui() {
        ui.add_space(20.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        section_heading(ui, rect, title, value);
        ui.add_space(theme::SPACE_SM);
    } else {
        ui.add_space(theme::SPACE_BLOCK);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        section_heading(ui, rect, title, value);
        ui.add_space(theme::SPACE_SM);
    }
}

fn section_heading(ui: &Ui, rect: Rect, title: &str, value: Option<&str>) {
    let mac = in_settings_ui();
    let font = if mac { theme::semibold(14.0) } else { theme::semibold(18.0) };
    let inset = if mac { 4.0 } else { 0.0 };
    ui.painter().text(pos2(rect.left() + inset, rect.center().y), Align2::LEFT_CENTER, title, font, theme::text());
    if let Some(v) = value {
        ui.painter().text(pos2(rect.right() - inset, rect.center().y), Align2::RIGHT_CENTER, v, theme::type_subtitle(), theme::text_subtitle());
    }
}

/// The value beside a section's heading: in a search, the category it's in.
fn settings_value(value: Option<&str>) -> Option<String> {
    FILTER.with_borrow(|f| if f.words.is_empty() { value.map(str::to_owned) } else { Some(f.tab.to_owned()) })
}

fn settings_frame(ctx: &egui::Context) -> egui::Frame {
    if in_settings_ui() {
        let light = theme::light();
        let accent = theme::current_accent(ctx);
        let fill = if light { theme::tint_surface(Color32::WHITE, accent, 0.025) } else { theme::tint_surface(LINER_CARD, accent, 0.065) };
        let stroke = theme::tier2_border();
        return egui::Frame::new()
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, stroke))
            .corner_radius(16.0)
            .inner_margin(egui::Margin::symmetric(16, 8));
    }
    egui::Frame::new()
        .fill(theme::glass_panel(0.06))
        .stroke(egui::Stroke::new(1.0, theme::tier2_border()))
        .corner_radius(theme::panel_radius())
        .inner_margin(egui::Margin::symmetric(16, 8))
}

pub(super) fn settings_card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    settings_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
}

/// A section of Settings: its heading, a line about it, and a card of rows. In a search
/// it shows only the rows that match, and nothing at all if none do.
pub(super) fn settings_section(ui: &mut Ui, title: &str, value: Option<&str>, note: Option<&str>, body: impl FnOnce(&mut Ui)) {
    if !filtering() {
        // The page's own name, above its first card, is already in the hero banner & header.
        if title.is_empty() || FILTER.with_borrow(|f| f.tab == title) {
            ui.add_space(theme::SPACE_MD);
        } else {
            section_label(ui, title, value);
        }
        if let Some(n) = note {
            widgets::note(ui, n, theme::type_subtitle(), theme::text_subtitle());
            ui.add_space(theme::SPACE_SM);
        }
        settings_card(ui, body);
        return;
    }
    FILTER.with_borrow_mut(|f| {
        f.section = title.to_owned();
        f.in_section = 0;
    });
    // In a child, for whether it had anything to show to decide if it takes up room.
    const HEADING: f32 = 60.0;
    let area = ui.available_rect_before_wrap();
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("settings-section", title)).max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
    child.add_space(HEADING);
    let mut card = settings_frame(&child.ctx().clone()).begin(&mut child);
    let w = card.content_ui.available_width();
    card.content_ui.set_width(w);
    body(&mut card.content_ui);
    if FILTER.with_borrow(|f| f.in_section > 0) {
        card.end(&mut child);
        let heading = Rect::from_min_size(pos2(area.left(), area.top() + 30.0), vec2(area.width(), 20.0));
        section_heading(ui, heading, title, settings_value(value).as_deref().filter(|v| *v != title));
        ui.advance_cursor_after_rect(child.min_rect());
    }
}

/// A settings row: title and description on the left, the control on the right. A search
/// that doesn't find it leaves it out.
pub(super) fn setting_row(ui: &mut Ui, title: &str, desc: Option<&str>, control: impl FnOnce(&mut Ui)) {
    setting_row_wide(ui, title, desc, 210.0, control);
}

/// A settings row whose controls take `control_w` rather than one control's 210.
pub(super) fn setting_row_wide(ui: &mut Ui, title: &str, desc: Option<&str>, control_w: f32, control: impl FnOnce(&mut Ui)) {
    setting_row_response(ui, title, desc, control_w, control);
}

/// A settings row, and its hover response; `None` when a search leaves it out.
fn setting_row_response(ui: &mut Ui, title: &str, desc: Option<&str>, control_w: f32, control: impl FnOnce(&mut Ui)) -> Option<egui::Response> {
    if !filter_show(ui, &format!("{title} {}", desc.unwrap_or_default())) {
        return None;
    }
    let w = ui.available_width();
    // A control wider than its room (a long button label, in some languages) takes
    // more, as wide as it was last frame, so the text never runs under it.
    let drawn = ui.scope_id().with(("setting-control", title));
    let drawn_h = ui.scope_id().with(("setting-control-h", title));
    let control_w = control_w.max(ui.data(|d| d.get_temp::<f32>(drawn)).unwrap_or(0.0));
    let control_h = ui.data(|d| d.get_temp::<f32>(drawn_h)).unwrap_or(0.0);
    let text_w = (w - control_w - 20.0).max(200.0);
    let base = widgets::ui_base();
    let mac = in_settings_ui();
    let title_font = if mac { theme::semibold(13.5) } else { theme::semibold(14.5) };
    let desc_font = if mac { theme::regular(12.0) } else { theme::regular(12.5) };
    let title_g = widgets::galley_based(ui, title, title_font, theme::text(), text_w, base);
    // Up to three lines, and as many again for each line the description starts itself.
    let desc_g = desc.map(|d| widgets::galley_wrapped_based(ui, d, desc_font, theme::text_dim(), text_w, 3 * (1 + d.matches('\n').count()), base));
    let text_h = title_g.size().y + desc_g.as_ref().map_or(0.0, |g| g.size().y + 3.0);
    let pad_y = if mac { 20.0 } else { 26.0 };
    let h = (text_h.max(control_h) + pad_y).max(if mac { 46.0 } else { 58.0 });
    let (rect, row) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let fade = if ui.is_enabled() { 1.0 } else { 0.45 };
    let top = rect.center().y - text_h / 2.0;
    // In a right-to-left language, the text starts at the right of its column.
    let x = |g: &egui::Galley| if base.is_some() { rect.left() + text_w - g.size().x } else { rect.left() };
    let title_pos = pos2(x(&title_g), top);
    widgets::galley_tipped(ui, title_pos, title_g.clone(), theme::with_alpha(theme::text(), fade), title);
    if let (Some(d), Some(g)) = (desc, desc_g) {
        let desc_pos = pos2(x(&g), top + title_g.size().y + 3.0);
        widgets::galley_tipped(ui, desc_pos, g, theme::with_alpha(theme::text_dim(), fade), d);
    }
    let ctl = Rect::from_min_max(
        pos2(rect.left() + text_w + 20.0, rect.top() + pad_y * 0.5),
        pos2(rect.right(), rect.bottom() - pad_y * 0.5),
    );
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(ctl).layout(egui::Layout::right_to_left(egui::Align::Center)));
    control(&mut cui);
    let used = cui.min_rect().width();
    let used_h = cui.min_rect().height();
    let mut dirty = false;
    if used > control_w + 0.5 {
        ui.data_mut(|d| d.insert_temp(drawn, used));
        dirty = true;
    }
    if (used_h - control_h).abs() > 0.5 && used_h > 0.0 {
        ui.data_mut(|d| d.insert_temp(drawn_h, used_h));
        dirty = true;
    }
    if dirty {
        ui.ctx().request_repaint();
    }
    Some(row)
}

pub(super) fn divider(ui: &mut Ui) {
    // A search has rows left out: each one it shows draws its own.
    if !filtering() {
        divider_line(ui);
    }
}

fn divider_line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let col = if in_settings_ui() {
        if theme::light() { Color32::from_black_alpha(14) } else { Color32::from_white_alpha(14) }
    } else {
        theme::glass_panel(0.07)
    };
    ui.painter().rect_filled(rect, 0.0, col);
}

/// On/off switch: Liner sage-green pill switch inside Settings, or preset toggle elsewhere.
pub(super) fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> egui::Response {
    if in_settings_ui() {
        let [tw, th] = [42.0_f32, 24.0_f32];
        let (rect, mut resp) = ui.allocate_exact_size(vec2(tw, th), Sense::click());
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        let value = *on;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, name));
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let t = theme::anim_bool(ui.ctx(), resp.id.with("t"), value, 0.16);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        let fade = if ui.is_enabled() { 1.0 } else { 0.45 };
        let light = theme::light();
        let off = if light {
            Color32::from_black_alpha((40.0 + 16.0 * h) as u8)
        } else {
            theme::lerp_color(Color32::from_rgb(48, 48, 52), Color32::from_rgb(60, 60, 66), h)
        };
        let on_col = theme::lerp_color(APP_ICON_ACCENT, APP_ICON_ACCENT_HOVER, h);
        let track_col = theme::lerp_color(off, on_col, t);
        ui.painter().rect_filled(rect, th * 0.5, theme::with_alpha(track_col, fade));
        let rim = Color32::from_white_alpha((24.0 * fade) as u8);
        if !light {
            ui.painter().rect_stroke(rect, th * 0.5, egui::Stroke::new(1.0, rim), egui::StrokeKind::Inside);
        }
        let knob_r = 9.0;
        let knob = pos2(egui::lerp(rect.left() + th * 0.5..=rect.right() - th * 0.5, t), rect.center().y);
        let knob_col = if light {
            Color32::WHITE
        } else {
            theme::lerp_color(Color32::from_rgb(198, 198, 206), Color32::WHITE, t)
        };
        ui.painter().circle_filled(knob + vec2(0.0, 0.8), knob_r, Color32::from_black_alpha((52.0 * fade) as u8));
        ui.painter().circle_filled(knob, knob_r, theme::with_alpha(knob_col, fade));
        return resp;
    }
    let tl = crate::preset::active().app.toggle_look;
    let [tw, th] = tl.size.unwrap_or([44.0, 26.0]);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(tw, th), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, name));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = theme::anim_bool(ui.ctx(), resp.id.with("t"), value, 0.16);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    let fade = if ui.is_enabled() { 1.0 } else { 0.4 };
    let off = theme::glass(0.16 + 0.06 * h);
    let off = if tl.outline { Color32::TRANSPARENT } else { off };
    ui.painter().rect_filled(rect, th / 2.0, theme::with_alpha(theme::lerp_color(off, accent, t), fade));
    if tl.outline && t < 1.0 {
        let line = match tl.off_outline {
            Some([px, a]) => egui::Stroke::new(px, theme::with_alpha(if theme::light() { Color32::BLACK } else { Color32::WHITE }, a * (1.0 - t) * fade)),
            None => egui::Stroke::new(1.5, theme::with_alpha(theme::text_dim(), (1.0 - t) * fade)),
        };
        ui.painter().rect_stroke(rect, th / 2.0, line, egui::StrokeKind::Inside);
    }
    if tl.on_outline && t > 0.0 {
        ui.painter().rect_filled(rect, th / 2.0, theme::with_alpha(theme::shade(1.0), t * fade));
        ui.painter().rect_stroke(rect, th / 2.0, egui::Stroke::new(2.0, theme::with_alpha(Color32::WHITE, t * fade)), egui::StrokeKind::Inside);
    }
    let knob_r = tl.knob.unwrap_or(20.0) / 2.0;
    let knob = pos2(egui::lerp(rect.left() + th / 2.0..=rect.right() - th / 2.0, t), rect.center().y);
    ui.painter().circle_filled(knob + vec2(0.0, 1.0), knob_r, theme::shade(0.25 * fade));
    // On a pale accent a white knob would vanish into its track.
    let pale = accent.r() as u32 + accent.g() as u32 + accent.b() as u32 > 620 && !tl.on_outline;
    let on_knob = if pale { Color32::from_gray(24) } else { Color32::WHITE };
    ui.painter().circle_filled(knob, knob_r, theme::with_alpha(if tl.outline && t < 0.5 { theme::text_dim() } else if t < 0.5 { Color32::WHITE } else { on_knob }, fade));
    resp
}

/// Whole seconds on a track like the volume slider's, with the ends labelled and the
/// value beside it: click or drag to set (scrolling over it scrolls the page).
fn seconds_slider(ui: &mut Ui, v: &mut u32, range: std::ops::RangeInclusive<u32>, name: &str) -> egui::Response {
    let mut f = *v as f32;
    let resp = step_slider(ui, &mut f, (*range.start() as f32, *range.end() as f32, 1.0), None, |v| format!("{v} s"), name);
    *v = f as u32;
    resp
}

/// A slider over `lo..=hi` in steps of `step`, for a settings row: the value, then the
/// track between its ends. It fills from `from` (`lo` when none) to the knob.
fn step_slider(ui: &mut Ui, v: &mut f32, range: (f32, f32, f32), from: Option<f32>, text: impl Fn(f32) -> String, name: &str) -> egui::Response {
    step_slider_home(ui, v, range, from, from, text, name)
}

/// [`step_slider`] with the fill's start and the double-click's home apart.
fn step_slider_home(ui: &mut Ui, v: &mut f32, (lo, hi, step): (f32, f32, f32), fill_from: Option<f32>, home: Option<f32>, text: impl Fn(f32) -> String, name: &str) -> egui::Response {
    let label = |ui: &mut Ui, g: std::sync::Arc<egui::Galley>, w: Option<f32>, color: Color32| {
        let (rect, _) = ui.allocate_exact_size(vec2(w.unwrap_or(g.size().x), 26.0), Sense::hover());
        ui.painter().galley(pos2(rect.right() - g.size().x, rect.center().y - g.size().y / 2.0), g, color);
    };
    let end = |ui: &Ui, v: f32| widgets::galley(ui, &text(v), theme::regular(12.0), theme::text_dim(), 60.0);
    let (hi_g, lo_g) = (end(ui, hi), end(ui, lo));
    label(ui, widgets::galley(ui, &text(*v), theme::semibold(13.0), theme::text(), 60.0), Some(40.0), theme::text());
    ui.add_space(6.0);
    label(ui, hi_g, None, theme::text_dim());
    // Shorter where the row hasn't the room (a narrow window), not over its description.
    let width = (ui.available_width() - lo_g.size().x - 2.0 * ui.spacing().item_spacing.x).clamp(60.0, 170.0);
    let resp = slider_track_home(ui, v, (lo, hi, step), fill_from, home, width, name);
    label(ui, lo_g, None, theme::text_dim());
    resp
}

/// Room for a step slider in a settings row: its value, its ends and the track.
const SLIDER_W: f32 = 310.0;

/// Just the track and knob of a step slider, `width` wide.
pub(super) fn slider_track(ui: &mut Ui, v: &mut f32, range: (f32, f32, f32), from: Option<f32>, width: f32, name: &str) -> egui::Response {
    slider_track_home(ui, v, range, from, from, width, name)
}

/// [`slider_track`] with the fill's start and the double-click's home apart.
pub(super) fn slider_track_home(ui: &mut Ui, v: &mut f32, (lo, hi, step): (f32, f32, f32), fill_from: Option<f32>, home: Option<f32>, width: f32, name: &str) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 16.0, 4.0));
    let old = *v;
    // Back home on a double-click, as the equalizer's bands go back to 0.
    if let Some(home) = home.filter(|_| resp.double_clicked()) {
        *v = home;
    } else if let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked())
    {
        let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
        *v = (((lo + t * (hi - lo)) / step).round() * step).clamp(lo, hi);
    }
    if *v != old {
        resp.mark_changed();
    }
    let value = *v;
    resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), value as f64, name));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || resp.dragged(), 0.12);
    let accent = theme::current_accent(ui.ctx());
    let x = |v: f32| egui::lerp(track.left()..=track.right(), (v - lo) / (hi - lo));
    let knob_x = x(value);
    let from_x = x(fill_from.unwrap_or(lo));
    widgets::paint_unified_slider(ui.painter(), track.left(), track.right(), track.center().y, from_x, knob_x, h, accent, ui.is_enabled(), false);
    resp
}

/// Draw a key cap whose right edge is at `right`; returns its left edge.
pub(super) fn keycap(ui: &Ui, right: egui::Pos2, key: &str) -> f32 {
    let g = widgets::galley(ui, key, theme::semibold(12.5), theme::text(), 200.0);
    let size = vec2((g.size().x + 18.0).max(30.0), 26.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - size.y / 2.0), size);
    ui.painter().rect_filled(rect, theme::corner(7.0), theme::glass(0.08));
    ui.painter().rect_stroke(rect, theme::corner(7.0), egui::Stroke::new(1.0, theme::glass(0.12)), egui::StrokeKind::Inside);
    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 2.0, rect.bottom() - 2.0), pos2(rect.right() - 2.0, rect.bottom())), 2.0, theme::shade(0.25));
    ui.painter().galley(rect.center() - g.size() / 2.0, g, theme::text());
    rect.left()
}

/// Theme preset gallery: one card per preset with its cover, name and creators.
#[allow(dead_code)]
fn themes(app: &mut App, ui: &mut Ui, shown: &[&crate::preset::Preset]) {
    let avail = ui.available_width();
    let gap = 16.0;
    let cols = ((avail + gap) / (200.0 + gap)).floor().max(1.0);
    let w = ((avail + gap) / cols - gap).floor();
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap + 4.0);
        ui.horizontal_wrapped(|ui| {
            for p in shown {
                let selected = app.theme_id == p.id;
                if theme_card(ui, p, w, selected, app.accent_color()).clicked() {
                    picked = Some(p.id.clone());
                }
            }
        });
    });
    if let Some(id) = picked {
        app.theme_id = id;
    }
}

fn theme_card(ui: &mut Ui, p: &crate::preset::Preset, w: f32, selected: bool, accent: Color32) -> egui::Response {
    let img_h = (w * 0.625).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, img_h + 52.0), Sense::click());
    let resp = named(resp, &tr!("extra-theme-accessible-name", name = p.name.as_str())).on_hover_cursor(egui::CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let s = theme::anim_bool(ui.ctx(), resp.id.with("s"), selected, 0.2);
    let img = Rect::from_min_size(rect.min, vec2(w, img_h));
    let painter = ui.painter();
    painter.rect_filled(rect.expand(6.0), theme::corner(16.0), theme::glass(0.04 * h + 0.06 * s));
    match crate::preset::cover(&p.id) {
        Some(bytes) => {
            egui::Image::from_bytes(format!("bytes://theme-cover/{}.jpg", p.id), bytes)
                .corner_radius(theme::corner(10.0))
                .paint_at(ui, img);
        }
        None => {
            // The built-in look has no screenshot: a small abstract of it instead.
            painter.rect_filled(img, theme::corner(10.0), Color32::from_rgb(22, 18, 28));
            let c = img.center();
            painter.circle_filled(c - vec2(w * 0.18, 0.0), img_h * 0.42, theme::with_alpha(accent, 0.35));
            painter.circle_filled(c + vec2(w * 0.2, img_h * 0.1), img_h * 0.36, theme::with_alpha(Color32::from_rgb(110, 80, 200), 0.3));
            painter.rect_filled(Rect::from_center_size(c - vec2(w * 0.22, 0.0), Vec2::splat(img_h * 0.42)), 6.0, theme::glass_panel(0.25));
            for (i, len) in [0.34f32, 0.42, 0.28].iter().enumerate() {
                let y = c.y - img_h * 0.12 + i as f32 * img_h * 0.13;
                let a = if i == 1 { 0.9 } else { 0.35 };
                painter.rect_filled(Rect::from_min_size(pos2(c.x - w * 0.02, y), vec2(w * len, img_h * 0.07)), 4.0, theme::with_alpha(Color32::WHITE, a));
            }
        }
    }
    if h > 0.0 {
        painter.rect_filled(img, theme::corner(10.0), theme::glass(0.06 * h));
    }
    if s > 0.0 {
        painter.rect_stroke(img.expand(2.0), theme::corner(12.0), egui::Stroke::new(2.5, theme::with_alpha(Color32::WHITE, s)), egui::StrokeKind::Outside);
        let badge = pos2(img.right() - 18.0, img.top() + 18.0);
        painter.circle_filled(badge, 12.0 * s, Color32::WHITE);
        widgets::icon_at(ui, badge, icon::CHECK, 14.0 * s, Color32::from_gray(15));
    }
    let name_y = img.bottom() + 10.0;
    widgets::text_at(ui, pos2(rect.left() + 2.0, name_y), &p.name, theme::semibold(14.5), theme::text(), w - 4.0);
    let by = if p.creators.is_empty() { tr!("extra-built-in").to_owned() } else { tr!("extra-theme-author", name = p.creators.join(", ")) };
    widgets::text_at(ui, pos2(rect.left() + 2.0, name_y + 20.0), &by, theme::regular(12.0), theme::text_faint(), w - 4.0);
    // Just where it comes from, on one small line: the card already has its name and maker.
    resp.on_hover_ui(|ui| {
        ui.add(egui::Label::new(egui::RichText::new(tr!("extra-theme-source", source = p.source.as_str())).font(theme::regular(12.0)).color(theme::text_dim())).extend());
    })
}

#[cfg(test)]
mod settings_search_tests {
    use super::*;

    fn words(q: &str) -> Vec<String> {
        q.to_lowercase().split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn either_spelling_finds_the_search_bar_and_no_theme() {
        for q in ["centered", "centred", "centred search bar"] {
            assert!(words_match(&words(q), "Appearance", "Centered search bar"), "{q}");
            assert!(!crate::preset::all().iter().any(|p| words_match(&words(q), "Themes", &format!("{} {} {}", p.name, p.creators.join(" "), p.blurb))), "{q}");
        }
        assert!(words_match(&words("color"), "Appearance", "Accent colour"));
        // Half typed, as it's spelt there.
        assert!(words_match(&words("colou"), "Themes", "Album-art colours"));
    }

    /// "mini" isn't found inside "Minimal" in a theme's description, unless it's the word
    /// still being typed. A setting's name still has words inside others.
    #[test]
    fn a_short_word_is_a_whole_word_in_a_theme() {
        let q = words("pill mini player");
        assert!(words_match(&q, "Window", "Pill mini player"));
        assert!(!crate::preset::all().iter().any(|p| theme_match(&q, "Themes", &format!("{} {} {}", p.name, p.creators.join(" "), p.blurb))));
        assert!(theme_match(&words("pill mini"), "Themes", "Minimal dark skin with a pill player bar"));
        assert!(theme_match(&words("tab bar"), "Themes", "Tabs in the top bar"));
        assert!(!theme_match(&words("tab bar"), "Themes", "Table in the top bar"));
        assert!(words_match(&words("auto play"), "Playback", "Autoplay"));
        assert!(words_match(&words("fade length"), "Playback", "Crossfade length"));
        assert!(words_match(&words("速度"), "再生", "再生速度"));
    }

    #[test]
    fn every_word_has_to_be_there_in_any_case() {
        assert!(words_match(&words("Close TRAY"), "Window", "Close to tray"));
        assert!(!words_match(&words("close discord"), "Window", "Close to tray"));
    }

    #[test]
    fn a_section_s_name_counts_for_its_rows() {
        assert!(words_match(&words("network"), "Network", "Test connection"));
        assert!(words_match(&words("network test"), "Network", "Test connection"));
    }

    /// Whether `control` ran for a row, and how much room the section took, while
    /// searching for `q`.
    fn section_with_a_row(q: &str) -> (bool, f32) {
        let ctx = egui::Context::default();
        let (mut ran, mut height) = (false, 0.0);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            FILTER.set(SettingsFilter { words: words(q), ..Default::default() });
            let top = ui.cursor().top();
            settings_section(ui, "Window", None, None, |ui| {
                setting_row(ui, "Close to tray", Some("Keeps the music playing."), |_| ran = true);
            });
            height = ui.cursor().top() - top;
            FILTER.take();
        });
        output.textures_delta.clear();
        (ran, height)
    }

    #[test]
    fn a_section_with_nothing_found_takes_no_room() {
        let (ran, height) = section_with_a_row("discord");
        assert!(!ran);
        assert_eq!(height, 0.0);
    }

    #[test]
    fn a_section_with_a_match_shows_it() {
        let (ran, height) = section_with_a_row("music");
        assert!(ran);
        assert!(height > 60.0, "the heading and the row need room, got {height}");
    }

    #[test]
    fn rows_elsewhere_are_never_filtered() {
        // Jam and transfer use the same rows, with no search on their pages.
        assert!(!filtering());
        assert!(filter_hit("anything at all"));
    }

    #[test]
    fn macos_settings_badges_and_history_work_for_all_tabs() {
        for tab in SettingsTab::ALL {
            assert!(!tab.label().is_empty());
            assert_ne!(tab.badge_color(), Color32::TRANSPARENT);
        }
        // Streamlined group ordering: Accounts -> Look -> Listening -> App.
        let groups = SettingsTab::groups();
        assert_eq!(groups[0].1, &[SettingsTab::Account, SettingsTab::YouTube]);
        assert_eq!(groups[1].1, &[SettingsTab::Appearance, SettingsTab::Mini]);
        assert_eq!(groups[2].1, &[SettingsTab::Playback, SettingsTab::Sound, SettingsTab::Lyrics]);
        assert_eq!(groups[3].1, &[SettingsTab::General, SettingsTab::About]);
        let ctx = egui::Context::default();
        assert_eq!(sync_settings_history(&ctx, SettingsTab::Account), (false, false));
        assert_eq!(sync_settings_history(&ctx, SettingsTab::Playback), (true, false));
        assert_eq!(sync_settings_history(&ctx, SettingsTab::Sound), (true, false));
    }

    #[test]
    fn settings_scope_switches_controls_to_macos_sizing() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 200.0))), ..Default::default() };
        let (mut tog_sz, mut drop_sz) = (Vec2::ZERO, Vec2::ZERO);
        let mut out = ctx.run_ui(raw, |ui| {
            let prev = IN_SETTINGS.replace(true);
            let mut flag = true;
            tog_sz = toggle(ui, &mut flag, "Switch").rect.size();
            drop_sz = dropdown_button(ui, "Linear", 120.0, "Drop").rect.size();
            IN_SETTINGS.set(prev);
        });
        out.textures_delta.clear();
        assert_eq!(tog_sz, vec2(42.0, 24.0));
        assert_eq!(drop_sz, vec2(120.0, 30.0));
    }
}

#[cfg(test)]
mod album_artist_tests {
    use super::by_album_artists;
    use crate::model::Link;

    fn names(n: &[&str]) -> Vec<Link> {
        n.iter().map(|n| Link { name: (*n).to_owned(), id: None }).collect()
    }

    /// A solo album's songs leave their artists out; a feature and a compilation's song
    /// name theirs. A duo's names in another order are still the album's.
    #[test]
    fn only_songs_by_others_than_the_album_artists_name_them() {
        let album = names(&["Lead"]);
        assert!(by_album_artists(&names(&["Lead"]), &album));
        assert!(!by_album_artists(&names(&["Lead", "Guest"]), &album));
        assert!(!by_album_artists(&names(&["Someone"]), &names(&["Various Artists"])));
        assert!(by_album_artists(&names(&["B", "A"]), &names(&["A", "B"])));
        assert!(!by_album_artists(&names(&["Lead"]), &[]));
        assert!(by_album_artists(&names(&["LEAD"]), &album));
        // Two artists of one name are told apart by their profiles.
        let linked = |id: &str| vec![Link { name: "Nova".to_owned(), id: Some(id.to_owned()) }];
        assert!(by_album_artists(&linked("UC_a"), &linked("UC_a")));
        assert!(!by_album_artists(&linked("UC_b"), &linked("UC_a")));
    }
}

#[cfg(test)]
mod eq_preset_tests {
    #[test]
    fn every_equalizer_preset_has_a_message() {
        for p in &crate::audio::eq::LINER_PRESETS {
            assert!(!p.name.is_empty());
            assert!(!p.hint_vi.is_empty(), "{}", p.id);
            assert!(!p.hint_en.is_empty(), "{}", p.id);
            assert!(p.gains.iter().all(|g| g.is_finite() && (-12.0..=12.0).contains(g)), "{}", p.id);
        }
    }
}

#[cfg(test)]
mod speed_dial_tests {
    use super::*;

    /// Listen again ("Nghe lại") lays out all cards in a single horizontal row.
    #[test]
    fn speed_dial_renders_single_row() {
        let ctx = egui::Context::default();
        let owned: Vec<Card> = (0..6)
            .map(|i| Card {
                title: format!("Track {i}"),
                subtitle: "Artist".into(),
                thumbs: Vec::new(),
                target: Target::Song(Track { id: format!("v{i}"), title: format!("Track {i}"), ..Default::default() }),
                round: false,
                links: Vec::new(),
                album: None,
                wide: i == 2,
            })
            .collect();
        let refs: Vec<&Card> = owned.iter().collect();
        let liked = HashSet::new();
        let mut acts = Vec::new();
        let mut shelf_height = 0.0_f32;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let resp = ui.vertical(|ui| {
                    speed_dial_shelf(ui, &liked, &mut acts, "test-speed-dial", "Nghe lại", None, None, &refs, None);
                });
                shelf_height = resp.response.rect.height();
            },
        );
        out.textures_delta.clear();
        // Header + 1 row of cards (~CARD + title/subtitle + padding) is well under 2 * CARD + 40px.
        // A 2-row layout would exceed 2 * CARD + 120px.
        assert!(shelf_height > CARD, "expected shelf height > {CARD}, got {shelf_height}");
        assert!(shelf_height < CARD * 2.0 + 40.0, "expected single-row shelf height < {}, got {shelf_height}", CARD * 2.0 + 40.0);
    }

    #[test]
    fn search_video_tab_follows_yt_music_first() {
        assert_eq!(super::SEARCH_SCOPES, &[super::Scope::Everywhere, super::Scope::Video]);
    }
}
