//! What the backend answers, applied to the app.

use std::collections::HashSet;
use std::time::Duration;

use souvlaki::MediaControlEvent;

use crate::audio::{AudioCmd, AudioEvent};
use crate::backend::{LinkTo, LinkUse, PlaylistChange, Req, Resp, SearchSection};
use crate::link::Link;
use crate::model::{ShelfKind, Target, Track};
use crate::ytm::{HomePage, Scope};

use crate::remote::{Cmd, RepeatMode};

use super::dialogs::DownloadConfirmation;
use super::{Action, App, Dialog, HomeState, LibTab, Page, PlayingAs, Repeat, Sleep, SongCredits, dev_var};

impl App {
    pub(super) fn pump(&mut self, ctx: &egui::Context, now: f64) {
        let cover = self.media_cover.lock().unwrap().take();
        // The listed track's art.
        if let Some((id, file)) = cover
            && self.current().is_some_and(|t| t.id == id)
            && let Some(m) = &mut self.media
        {
            m.set_cover(&file);
        }
        while let Ok(r) = self.ch.resp_rx.try_recv() {
            self.on_resp(r, now);
        }
        while let Ok(ev) = self.ch.audio_rx.try_recv() {
            match ev {
                AudioEvent::Started { generation } => {
                    self.queue.confirm_playback(generation);
                    if generation == self.generation {
                        self.sync_outro_lyric_end();
                        self.sync_outro_sb_end();
                        if self.sing.enabled || self.spatial.enabled {
                            self.ensure_ai_sing_stem();
                        }
                    }
                }
                AudioEvent::Finished { generation } if generation == self.generation && self.sleep == Some(Sleep::SongEnd) => {
                    self.left_at_end();
                    self.sleep_at_song_end();
                }
                // A-B repeat comes before the next song: a song that ran out (or began
                // fading out) inside its loop goes back to the loop's start.
                AudioEvent::Finished { generation } if generation == self.generation && self.ab_stretch().is_some() => {
                    if let Some((start, _)) = self.ab_stretch() {
                        self.loop_sought = Some(std::time::Instant::now());
                        self.play_current_at(Duration::from_secs_f64(start), false);
                    }
                }
                AudioEvent::Finished { generation } if generation == self.generation => {
                    self.left_at_end();
                    let repeat_one = self.repeats_one();
                    self.auto_advance(repeat_one);
                    if !repeat_one {
                        // The last song ran out: radio's next songs carry on when they come.
                        self.ended = self.queue.at_end() && !self.buffering;
                        if self.ended {
                            self.top_up();
                        }
                    }
                }
                AudioEvent::Finished { .. } => {}
                // Crossfade into the next song, or into the song again on Repeat one; the
                // end of the queue waits for the end.
                // With the sleep timer set to the song's end, it plays out instead (`Finished`).
                // Looping a stretch, `keep_looping` goes back at its end: a song whose music
                // ends before its length asks for the next one before that end (and asks
                // again after the seek back). Missed, `Finished` goes back.
                AudioEvent::Ending { generation } if generation == self.generation && self.sleep != Some(Sleep::SongEnd) && self.ab_stretch().is_some() => {}
                AudioEvent::Ending { generation } if generation == self.generation && self.sleep != Some(Sleep::SongEnd) => {
                    self.handoff = true;
                    self.auto_advance(self.repeats_one());
                    self.handoff = false;
                }
                AudioEvent::Ending { .. } => {}
                AudioEvent::PrepareNext { generation } => self.stage_next(generation),
                AudioEvent::GaplessAdvanced { generation } => {
                    self.on_gapless_advanced(generation);
                    if self.sing.enabled || self.spatial.enabled {
                        self.ensure_ai_sing_stem();
                    }
                }
                AudioEvent::Interrupted { generation, at, failure } if generation == self.generation => self.recover(at, failure),
                AudioEvent::Interrupted { .. } => {}
                AudioEvent::Error(e) => self.toast(e),
            }
        }
        while let Ok(ev) = self.ch.media_rx.try_recv() {
            match ev {
                MediaControlEvent::Play if self.resume_at.is_some() => self.toggle(),
                MediaControlEvent::Play => self.audio.send(AudioCmd::Resume),
                MediaControlEvent::Pause | MediaControlEvent::Stop
                    if self.audio_focus.as_ref().is_some_and(crate::audio_focus::AudioFocus::is_media_pause_suppressed) => {}
                MediaControlEvent::Pause | MediaControlEvent::Stop => self.audio.send(AudioCmd::Pause),
                MediaControlEvent::Toggle => self.toggle(),
                MediaControlEvent::Next => self.next(),
                MediaControlEvent::Previous => self.prev(),
                // The window from the OS's media controls (KDE's, say; GNOME's use the .desktop file).
                MediaControlEvent::Raise => self.show_window(ctx),
                MediaControlEvent::Quit => self.quit(ctx),
                // As the Shuffle and Repeat buttons do (a jam guest can't shuffle); either
                // way the widget hears back what the app has now.
                MediaControlEvent::SetShuffle(on) => {
                    if on != self.queue.shuffled() {
                        self.toggle_shuffle();
                    }
                    if let Some(m) = &mut self.media {
                        m.resend_shuffle();
                    }
                }
                MediaControlEvent::SetLoopStatus(status) => {
                    self.queue.repeat = crate::media::repeat_from_os(status);
                    if let Some(m) = &mut self.media {
                        m.resend_repeat();
                    }
                }
                MediaControlEvent::SetVolume(v) => {
                    if let Some(v) = crate::media::volume_from_os(v) {
                        self.audio.set_volume(v);
                    }
                }
                // Seeks go the way the seek bar's do: to the host in a jam, to the start
                // point of a song not loaded yet, and none without a length to keep them in.
                ev => {
                    let len = self.audio.status.duration().or(self.current().and_then(|t| t.duration).map(|d| Duration::from_secs(d as u64)));
                    if let Some(len) = len
                        && let Some(at) = crate::media::seek_target(&ev, self.audio.status.position(), len)
                    {
                        self.apply(Action::Seek(at.as_secs_f32()));
                    }
                }
            }
        }
        for cmd in self.remote.drain() {
            self.on_remote(cmd);
        }
        if self.left_from.is_none() && self.audio.status.started(self.generation) {
            self.left_from = self.current().map(|t| t.id.clone());
        }
        if self.buffering && self.audio.status.started(self.generation) {
            self.buffering = false;
            self.skip_streak = 0;
            self.prefetch_next();
            // Dev hook: YTM_SEEK=<secs> jumps into the first track once it starts.
            if self.generation == 1 {
                if let Some(s) = std::env::var("YTM_SEEK").ok().and_then(|v| v.parse::<f32>().ok()) {
                    self.audio.send(AudioCmd::Seek(Duration::from_secs_f32(s)));
                }
                // YTM_SEEK_LATER=<secs>@<delay> seeks again that many seconds later.
                if let Some((s, d)) = dev_var("YTM_SEEK_LATER").and_then(|v| v.split_once('@')).and_then(|(s, d)| Some((s.parse::<f32>().ok()?, d.parse::<f32>().ok()?))) {
                    let audio = self.audio.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs_f32(d));
                        audio.send(AudioCmd::Seek(Duration::from_secs_f32(s)));
                    });
                }
            }
        }
        // Sorted playlists load again when it's time, for their new order. One whose load
        // ended without its first page (it failed) stops waiting, so Sort comes back.
        let mut due = Vec::new();
        let lists = &self.lists;
        self.sorting.retain(|id, w| {
            if w.take_due(now) {
                due.push(id.clone());
                return true;
            }
            !w.awaiting() || lists.loading(id) || lists.moving(id)
        });
        for id in due {
            self.load_list(&id, false, true);
        }
        if self.suggest_due.is_some_and(|d| now >= d) {
            self.suggest_due = None;
            let q = self.search_text.trim().to_owned();
            match crate::link::parse(&q) {
                // A link isn't searched for: its song shows instead.
                Some(link) => {
                    if matches!(link, Link::Song { .. }) && self.link_preview.as_ref().is_none_or(|(l, song)| *l != link || song.is_err()) {
                        self.backend.request(Req::Link { link, to: LinkUse::Preview });
                    }
                }
                // An empty box signed in shows the account's recent searches.
                None if !q.is_empty() || self.logged_in => self.backend.request(Req::Suggest { query: q, round: self.suggest_round }),
                None => {}
            }
        }
    }

    fn on_remote(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Toggle => self.toggle(),
            Cmd::Next => self.next(),
            Cmd::Prev => self.prev(),
            Cmd::VolumeUp => self.nudge_volume(true),
            Cmd::VolumeDown => self.nudge_volume(false),
            Cmd::SetVolume(v) => self.audio.set_volume(v.clamp(0.0, 1.0)),
            Cmd::Like(v) => {
                // Asked for outright: holding the heart is for clicks that might slip.
                if let Some(action) = self.heard_like_action(v.unwrap_or(!self.heard_liked())) {
                    self.apply(action);
                }
            }
            Cmd::Dislike(v) => {
                let Some(track) = self.playing_track().cloned() else { return };
                let disliked = self.ratings.get(&track.id) == Some(crate::ytm::SongRating::Dislike);
                let want = v.unwrap_or(!disliked);
                if want && !disliked {
                    self.apply(Action::Dislike(track));
                } else if !want && disliked {
                    self.apply(Action::RemoveDislike(track.id));
                }
            }
            Cmd::Shuffle => self.toggle_shuffle(),
            Cmd::Repeat(mode) => {
                self.queue.repeat = match mode {
                    Some(RepeatMode::Off) => Repeat::Off,
                    Some(RepeatMode::All) => Repeat::All,
                    Some(RepeatMode::One) => Repeat::One,
                    None => self.queue.repeat.next(),
                };
            }
        }
    }

    fn on_resp(&mut self, r: Resp, now: f64) {
        match r {
            Resp::Home(page) => self.on_home(page),
            Resp::HomeMore(page) => {
                if let Some(h) = &mut self.home {
                    h.shelves.extend(page.shelves);
                    h.continuation = page.continuation;
                    h.loading_more = None;
                }
            }
            Resp::Explore(e) => {
                self.chart_country = Some(e.chart_country.clone());
                self.charts_loading = false;
                self.explore = Some(e);
                self.explore_fetched_at = Some(std::time::Instant::now());
                if self.page == Page::Explore {
                    self.loading = false;
                }
            }
            Resp::Charts { country, charts } => {
                if self.chart_country.as_deref() == Some(country.as_str()) {
                    self.charts_loading = false;
                    if let Some(e) = &mut self.explore {
                        e.charts = charts.playlists;
                        e.top = charts.top;
                        e.top_artists = charts.top_artists;
                        e.chart_country = charts.selected_country;
                        if !charts.countries.is_empty() {
                            e.chart_countries = charts.countries;
                        }
                    }
                }
            }
            Resp::Mood(m) => {
                if self.page == Page::Mood(m.params.clone()) {
                    self.loading = false;
                }
                if self.mood.as_ref().is_some_and(|old| old.params != m.params) {
                    self.park_mood();
                }
                self.mood = Some(m);
                self.mood_fetched_at = Some(std::time::Instant::now());
            }
            Resp::VideoStream { video_id, max_height, stream } => {
                // Not one asked for before the quality changed.
                let offset_ms = self.video_clock_offset_ms();
                if let Some((id, player)) = &mut self.video
                    && *id == video_id
                    && max_height == self.video_quality
                {
                    let none = stream.is_none();
                    *player = stream.map(|s| {
                        crate::video::Player::start_with_offset(
                            s,
                            self.backend.http(),
                            self.audio.status.clone(),
                            offset_ms,
                        )
                    });
                    if none {
                        // Not the picture from before a change of quality, frozen.
                        self.video_frame = None;
                        self.toast(crate::tr!("status-video-unavailable"));
                    }
                }
            }
            Resp::Canvas { video_id, clip } => {
                if let Some(c) = self.cover_clip.as_mut().filter(|c| c.id == video_id) {
                    c.player = clip.clone().map(|url| crate::video::Loop::start(url, self.backend.http(), c.px));
                    c.url = clip;
                }
            }
            Resp::Search(r) => {
                if self.smoke.as_ref() == Some(&r.query) {
                    self.smoke = None;
                    if !r.tracks.is_empty() {
                        log::info!("smoke: playing {}", r.tracks[0].title);
                        self.play_list(r.tracks.clone(), 0);
                    }
                }
                if self.search.as_ref().is_some_and(|old| old.query != r.query) {
                    self.park_search();
                }
                self.search = Some(r);
                self.search_fetched_at = Some(std::time::Instant::now());
                self.loading = false;
            }
            // Kept while its search is the page shown.
            Resp::SearchIn(r) if self.page == Page::Search(r.query.clone()) => {
                if self.scope_for(&r.query) == r.scope {
                    self.loading = false;
                }
                self.scoped.retain(|s| s.scope != r.scope);
                self.scoped.push(r);
            }
            Resp::SearchIn(_) => {}
            Resp::SearchMore { query, scope, section, token, tracks, continuation } => {
                self.more_search(query, scope, section, token, tracks, continuation);
            }
            Resp::SearchForgotten => {
                // Replies dropped meanwhile left the list behind what's typed: ask again.
                self.forgets_pending = self.forgets_pending.saturating_sub(1);
                if self.forgets_pending == 0 {
                    self.suggest_due = Some(now);
                }
            }
            Resp::SpeedDialChanged { pinned } => {
                self.toast(if pinned { crate::tr!("status-speed-dial-pinned") } else { crate::tr!("status-speed-dial-unpinned") });
                // The shelf is YouTube Music's to fill: ask for it again so a pinned item
                // shows where it now belongs, and one unpinned that isn't played anymore goes.
                if self.page == Page::Home && !self.home_mood {
                    self.request_home(None);
                }
            }
            Resp::Suggest { query, round, mut terms, mut hits } => {
                if round == self.suggest_round && self.search_text.trim() == query {
                    // Explicit songs stay out while those are hidden. (Episodes come only
                    // with podcasts shown: see `ytm::suggestions`.)
                    hits.retain(|c| !matches!(&c.target, Target::Song(t) if self.hide_explicit && t.explicit));
                    if query.is_empty() {
                        terms = self.merge_empty_suggestions(&terms);
                        hits.clear();
                    }
                    self.suggestions = (query, terms, hits);
                    self.suggest_sel = None;
                }
            }
            Resp::Collection { load, c, more } => {
                // Picked rows go by number: they only stand while the rows stay where they are.
                let id = c.id.clone();
                let rows = |app: &Self| app.opened(&id).map(|o| o.c.tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>());
                let before = rows(&*self);
                self.collection_in(load, c, more);
                // A sort waiting for its order, from this load (an older one isn't kept).
                let sorted = self.lists.get(&id).filter(|o| o.load == load).zip(self.sorting.get_mut(&id)).is_some_and(|(o, w)| w.arrived(&o.c.sorts, now));
                if sorted {
                    self.sorting.remove(&id);
                }
                if self.page_list() == Some(id.as_str()) && rows(&*self) != before {
                    self.selection.clear();
                }
            }
            Resp::CollectionMore { id, load, tracks, set_ids, more, failed } => {
                self.collection_more(id, load, tracks, set_ids, more, failed);
            }
            Resp::Artist(mut a) => {
                // Asked for before a subscribe here was answered, it can be from before that.
                if let Some(channel) = &a.channel_id {
                    a.subscribed = self.subscriptions.shown(channel, a.subscribed, a.asked);
                }
                // A slow answer for an artist left meanwhile still gets parked into the LRU cache
                // so returning to that artist is instant!
                if matches!(&self.page, Page::Artist(id) if *id != a.id) {
                    self.artist_cache.retain(|(k, _, _)| k != &a.id);
                    self.artist_cache.insert(0, (a.id.clone(), std::time::Instant::now(), a));
                    self.artist_cache.truncate(16);
                    return;
                }
                if self.page == Page::Artist(a.id.clone()) {
                    self.loading = false;
                }
                if self.artist.as_ref().is_some_and(|old| old.id != a.id) {
                    self.park_artist();
                }
                self.artist = Some(a);
                self.artist_fetched_at = Some(std::time::Instant::now());
            }
            Resp::ArtistReleases { id, asked, shelf, page } => {
                let Some(artist) = self.artist.as_mut().filter(|a| a.id == id && a.asked == asked) else { return };
                if let Some(shelf) = artist.releases.get_mut(shelf) {
                    let link = crate::model::Link { name: artist.name.clone(), id: Some(id) };
                    shelf.finish(page, &link);
                }
            }
            Resp::Library(mut l) => {
                // A half that didn't load keeps what was shown (or last launch's sidebar),
                // rather than emptying it.
                if l.playlists_failed {
                    l.playlists = self
                        .library
                        .as_ref()
                        .map(|o| o.playlists.clone())
                        .or_else(|| {
                            self.sidebar_cache
                                .as_ref()
                                .map(|c| c.iter().filter(|x| matches!(x.target, Target::Playlist(_))).cloned().collect())
                        })
                        .unwrap_or_default();
                }
                if l.albums_failed {
                    l.albums = self
                        .library
                        .as_ref()
                        .map(|o| o.albums.clone())
                        .or_else(|| {
                            self.sidebar_cache
                                .as_ref()
                                .map(|c| c.iter().filter(|x| matches!(x.target, Target::Album(_))).cloned().collect())
                        })
                        .unwrap_or_default();
                }
                if l.artists_failed {
                    l.artists = self.library.as_ref().map(|o| o.artists.clone()).unwrap_or_default();
                }
                // What it says of a playlist edited here lately can be from before that.
                let edited: Vec<String> = l.playlists.iter().filter_map(|c| match &c.target {
                    Target::Playlist(id) if self.lists.edits.pending(id) => Some(id.clone()),
                    _ => None,
                }).collect();
                // One deleted here, waiting on its Undo, stays out.
                l.playlists.retain(|c| !matches!(&c.target, Target::Playlist(p) if self.deleting_soon(p)));
                // Merge locally saved external albums/playlists (Apple Music, Spotify, Deezer, etc.)
                // so YouTube Music library reloads never wipe them out.
                self.merge_saved_external(&mut l);
                // Protect pending/recent Save-to-Library & Remove-from-Library clicks from stale YTM responses.
                self.library_saves.reconcile_library(&mut l);
                super::saved::albums_in(l.albums.iter().filter_map(|c| match &c.target {
                    Target::Album(id) => Some(id.as_str()),
                    _ => None,
                }));
                super::saved::playlists_in(l.playlists.iter().filter_map(|c| match &c.target {
                    Target::Playlist(id) => Some(id.as_str()),
                    _ => None,
                }));
                self.library = Some(l);
                self.library_fetched_at = Some(std::time::Instant::now());
                for id in edited {
                    self.sync_card_count(&id);
                }
                self.loading = false;
            }
            Resp::History(h) => {
                self.history = Some(h);
                self.history_fetched_at = Some(std::time::Instant::now());
                self.loading = false;
            }
            Resp::UploadDeleted(t) => {
                self.set_uploads(t);
                self.uploads_fetched_at = Some(std::time::Instant::now());
                self.toast(crate::tr!("status-upload-deleted"));
            }
            Resp::Uploads(t) => {
                self.set_uploads(t);
                self.uploads_fetched_at = Some(std::time::Instant::now());
                if self.page == Page::Library(LibTab::Uploads) {
                    self.loading = false;
                }
            }
            Resp::DownloadProgress { id, title, format, pct, stage } => {
                if let Some(task) = self.active_exports.iter_mut().find(|t| t.id == id) {
                    task.pct = pct.max(task.pct);
                    task.stage = stage;
                } else {
                    self.active_exports.push(super::actions::ExportTask {
                        id,
                        title,
                        format,
                        pct,
                        stage,
                        state: super::actions::ExportState::Running,
                        started_at: now,
                    });
                }
            }
            Resp::Downloaded { id, title, format, path, effects } => {
                log::info!("downloaded {format} to {}", path.display());
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or(title.as_str()).to_owned();
                if let Some(task) = self.active_exports.iter_mut().find(|t| t.id == id) {
                    task.pct = 100;
                    task.stage = format!("Đã lưu: {name}");
                    task.state = super::actions::ExportState::Done {
                        path: path.clone(),
                        effects: effects.clone(),
                        finished_at: now,
                    };
                } else {
                    self.active_exports.push(super::actions::ExportTask {
                        id,
                        title: title.clone(),
                        format: format.clone(),
                        pct: 100,
                        stage: format!("Đã lưu: {name}"),
                        state: super::actions::ExportState::Done {
                            path: path.clone(),
                            effects: effects.clone(),
                            finished_at: now,
                        },
                        started_at: now,
                    });
                }
                self.all_downloaded.clear();
                if self.page == Page::Library(LibTab::Downloads) {
                    self.reload_downloads();
                }
            }
            Resp::DownloadFailed { id, title, format, reason } => {
                log::warn!("download {format} failed for {title}: {reason}");
                if let Some(task) = self.active_exports.iter_mut().find(|t| t.id == id) {
                    task.stage = reason.clone();
                    task.state = super::actions::ExportState::Failed {
                        finished_at: now,
                    };
                } else {
                    self.active_exports.push(super::actions::ExportTask {
                        id,
                        title: title.clone(),
                        format: format.clone(),
                        pct: 0,
                        stage: reason.clone(),
                        state: super::actions::ExportState::Failed {
                            finished_at: now,
                        },
                        started_at: now,
                    });
                }
            }
            Resp::Deleted { id, title, path } => {
                if let Some(path) = &path {
                    log::info!("deleted {}", path.display());
                    self.toast(crate::tr!("status-deleted", title = title.as_str()));
                }
                self.all_downloaded.clear();
                self.drop_download_row(&id);
            }
            Resp::KeptDeleted(ids) => {
                self.toast(crate::tr!("status-kept-cleaned-up", count = ids.len()));
                self.all_downloaded.clear();
                for id in &ids {
                    self.drop_download_row(id);
                }
            }
            Resp::Downloads(runs) => self.on_download_runs(runs),
            Resp::KeptDownloadChecked(kept) => self.kept_download_checked(kept),
            Resp::ConfirmDownload { target, title, tracks, count, kept } => {
                if kept.as_ref().is_some_and(|k| !self.kept_pending.get(&k.id).is_some_and(|p| p.same(k))) {
                    return;
                }
                self.download_confirmations.push(DownloadConfirmation { target, title, tracks, count, kept: kept.is_some(), manual: kept.is_none() });
            }
            Resp::Uploaded { done, failed } => {
                self.toast(match (done, failed.len()) {
                    (_, 0) => crate::tr!("status-upload-complete", count = done),
                    (0, _) => crate::tr!("status-upload-failed", details = failed.join(", ")),
                    _ => crate::tr!("status-upload-partial", count = done, details = failed.join(", ")),
                });
            }
            Resp::Lyrics { video_id, lyrics } => {
                if self.playing_id() == Some(video_id.as_str()) {
                    let prev_sig = self.lyrics.as_ref().filter(|(id, _)| *id == video_id).map(|(_, old)| {
                        (self.lyric_prefs.choose(&video_id, old), old.sources.len())
                    });
                    let available = self.lyric_prefs.available(&lyrics);
                    let shown = self.lyric_prefs.choose(&video_id, &lyrics);
                    if prev_sig != Some((shown, lyrics.sources.len())) {
                        let missing: Vec<&str> = self.lyric_prefs.order.iter().filter(|(p, on)| *on && !available.contains(p)).map(|(p, _)| p.key()).collect();
                        log::info!(
                            "lyrics: showing {} ({}/{}); available: {}; no lyrics from: {}",
                            shown.map_or("nothing", |p| p.key()),
                            shown.and_then(|p| available.iter().position(|x| *x == p)).map_or(0, |i| i + 1),
                            available.len(),
                            available.iter().map(|p| p.key()).collect::<Vec<_>>().join(", "),
                            missing.join(", ")
                        );
                    }
                    let auto_plain = if self.ai_align_auto {
                        shown
                            .and_then(|p| lyrics.get(p))
                            .filter(|l| l.sync == crate::lyrics::Sync::None)
                            .cloned()
                    } else {
                        None
                    };
                    self.lyrics = Some((video_id.clone(), lyrics));
                    self.sync_outro_lyric_end();
                    if let Some(plain) = auto_plain {
                        self.trigger_ai_align(video_id, plain);
                    }
                }
            }
            Resp::AiAlignProgress { video_id, status } => {
                self.ai_align_status = Some((video_id, status));
            }
            Resp::AiAlignDone { video_id, aligned } => {
                if self.ai_align_status.as_ref().is_some_and(|(id, _)| id == &video_id) {
                    self.ai_align_status = None;
                }
                if let Some((id, set)) = &mut self.lyrics
                    && *id == video_id
                {
                    set.sources.retain(|l| l.provider != crate::lyrics::Provider::AiAligned);
                    set.sources.push(aligned);
                    set.sources.sort_by_key(|l| crate::lyrics::Provider::ALL.iter().position(|p| *p == l.provider));
                    self.lyric_view.reset();
                    self.video_lyric_view.reset();
                }
                self.sync_outro_lyric_end();
                self.toast("✦ Đã căn khớp lời bài hát bằng AI!");
            }
            Resp::AiAlignFailed { video_id, reason } => {
                if self.ai_align_status.as_ref().is_some_and(|(id, _)| id == &video_id) {
                    self.ai_align_status = None;
                }
                log::warn!("ai-align failed for {video_id}: {reason}");
                self.toast(format!("Căn lời AI: {reason}"));
            }
            Resp::AiSingProgress { generation, status, ai_live } => {
                if generation == self.generation && self.sing.enabled {
                    self.ai_sing_status = Some((generation, status, ai_live));
                }
            }
            Resp::AiSingDone { generation } => {
                if generation == self.generation && self.sing.enabled {
                    self.ai_sing_status = Some((
                        generation,
                        "AI tách giọng chuẩn phòng thu · Giữ 100% Bass & Nhạc nền".to_owned(),
                        true,
                    ));
                }
            }
            Resp::AiSingFailed { video_id, generation, reason } => {
                log::warn!("ai-sing failed for {video_id} (gen {generation}): {reason}");
                if generation == self.generation && self.sing.enabled {
                    self.ai_sing_status = Some((
                        generation,
                        "Đang dùng chế độ DSP giữ bass (AI tạm không khả dụng)".to_owned(),
                        false,
                    ));
                }
            }
            Resp::UnisonCredit { video_id, credits } => {
                if let Some((id, set)) = &mut self.lyrics
                    && *id == video_id
                {
                    for (provider, credit) in credits {
                        if let Some(l) = set.sources.iter_mut().find(|l| l.provider == provider && l.unison.as_ref().is_some_and(|c| c.submitter.is_none())) {
                            l.unison = Some(credit);
                        }
                    }
                }
            }
            Resp::CommentsPage { token, page } => super::comments::on_page(&token, page),
            Resp::Related { generation, epoch, shelves } => {
                self.related.on_page(generation, epoch, self.backend.api().epoch(), shelves);
            }
            Resp::ArtistPicture { id, pic } => {
                self.artist_pics.insert(id, pic);
            }
            Resp::Segments { video_id, segments } => {
                if self.segments_cache.len() >= 256 {
                    self.segments_cache.clear();
                }
                self.segments_cache.insert(video_id.clone(), segments.clone());
                if self.playing_id() == Some(video_id.as_str()) {
                    log::info!("sponsorblock: {} segment(s) for {video_id}", segments.len());
                    let has_intro = segments.iter().any(|s| s.non_music && s.start <= 1.5 && s.end > 1.5);
                    let has_any_leading = segments.iter().any(|s| s.start <= 1.5 && s.end > 1.5);
                    self.segments = Some((video_id.clone(), segments));
                    self.sync_outro_sb_end();
                    // Trigger background acoustic cross-correlation when playing a YouTube video
                    // (even if YouTube omitted `musicVideoType`) or when SponsorBlock marks any
                    // leading skip segment so studio lyrics lock to exact vocal timing.
                    if (!has_intro || has_any_leading)
                        && self.mv_sync_asked.as_deref() != Some(video_id.as_str())
                        && let Some(track) = self.playing_track().filter(|t| t.is_video_stream() || has_any_leading).cloned()
                    {
                        self.mv_sync_asked = Some(video_id.clone());
                        self.backend.request(Req::SyncMvOffset { video_id, track });
                    }
                }
            }
            Resp::MvOffset { video_id, offset_ms, confidence } => {
                if self.playing_id() == Some(video_id.as_str()) {
                    let secs = offset_ms as f64 / 1000.0;
                    log::info!("mv-sync: applied {secs:+.2}s auto-offset for {video_id} (conf {confidence:.2})");
                    self.mv_auto_offset = Some((video_id, secs, confidence));
                    self.lyric_view.reset();
                    self.video_lyric_view.reset();
                }
            }
            Resp::PairOffset { mv_id, studio_id, offset_ms, confidence } => {
                log::info!("mv-pair-sync: applied {offset_ms:+} ms for video {mv_id} / audio {studio_id} (conf {confidence:.2})");
                if self.pair_offsets.len() >= 256 {
                    self.pair_offsets.clear();
                }
                self.pair_offsets.insert((mv_id.clone(), studio_id.clone()), offset_ms);
                if let Some(Some(mv)) = self.music_videos.get_mut(&studio_id)
                    && mv.video.id == mv_id
                    && mv.offset_ms == 0
                {
                    mv.offset_ms = offset_ms;
                }
                if self.playing_id() == Some(studio_id.as_str())
                    && let Some((vid, Some(player))) = &self.video
                    && *vid == mv_id
                {
                    player.set_clock_offset_ms(offset_ms);
                }
            }
            Resp::LyricsExtras { video_id, source, target, extras } => {
                if self.playing_id() == Some(video_id.as_str()) {
                    self.lyrics_extras = Some((video_id, source, target, extras));
                }
            }
            Resp::Art { key, art } => {
                // An older request's failure doesn't take away a cover already showing.
                let covered = self.art_key.as_deref() == Some(key.as_str()) && !self.art_uncovered;
                if self.current_id() == Some(key.as_str()) && (art.is_some() || !covered) {
                    self.art_uncovered = art.is_none();
                    // No cover: the idle backdrop's colours, not the song before's (#356).
                    let mut art = art.unwrap_or_else(crate::art::idle);
                    crate::art::soften(&mut art, self.look().background.blur_passes.saturating_sub(6));
                    self.mini.cover_changed();
                    self.track_art = Some(art);
                    self.art_key = Some(key);
                    // An animated cover on screen keeps its own colours.
                    self.show_cover_colours(now);
                }
            }
            // Smart shuffle's: only the latest one asked for, while the queue is still
            // shuffled with that song playing. Never autoplay's, which adds to the end.
            Resp::Radio { seed, tracks, smart: true, .. } => {
                if self.smart_seed.as_ref() == Some(&seed) {
                    self.smart_seed = None;
                    if self.smart_shuffle && self.current_id() == Some(seed.as_str()) {
                        self.queue.mix_in(tracks);
                    }
                }
            }
            Resp::Radio { seed, tracks, smart: false, ask } => {
                // A radio asked for since (`start_radio`) replaced this one.
                if self.radio_pending != Some(ask) {
                    return;
                }
                self.radio_pending = None;
                // Autoplay's, and it was turned off meanwhile (#648).
                if !self.autoplay && self.radio_top_up == Some(ask) {
                    return;
                }
                // For a queue since replaced: the one playing now gets its own.
                if !self.queue.entries.iter().any(|e| e.track.id == seed) {
                    self.top_up();
                    return;
                }
                let had = self.queue.entries.len();
                self.queue.add_radio(&seed, tracks);
                let grew = self.queue.entries.len() > had;
                if std::mem::take(&mut self.ended) && grew {
                    // The track ended while radio was loading: continue now, preserving
                    // Video tab if the user was watching video when the song finished.
                    self.auto_advance(false);
                } else if !self.buffering {
                    self.prefetch_next();
                }
            }
            // Its error is shown already.
            Resp::RadioFailed { ask } => {
                self.radio_pending.take_if(|p| *p == ask);
            }
            Resp::Link { link, to: LinkUse::Preview, found } => {
                if crate::link::parse(&self.search_text).as_ref() == Some(&link) {
                    self.link_preview = match found {
                        Ok(LinkTo::Song(t)) => Some((link, Ok(t))),
                        Ok(_) => None,
                        // Drawn as it is under the search box, not through `toast`.
                        Err(e) => Some((link, Err(super::without_urls(e)))),
                    };
                }
            }
            Resp::Link { found: Ok(LinkTo::Song(t)), to: LinkUse::Queue, .. } => self.apply(Action::Enqueue(t)),
            Resp::Link { found: Err(e), to: LinkUse::Queue, .. } => self.toast(e),
            Resp::Link { link, found, .. } => {
                // Unless something else was asked for meanwhile.
                if self.link_pending.take_if(|l| *l == link).is_none() {
                    return;
                }
                match found {
                    Err(e) => self.toast(e),
                    Ok(LinkTo::Page(target)) => self.apply(Action::Open(target)),
                    Ok(LinkTo::Song(t)) => self.play_from_link(&link, |app| app.play_linked(t)),
                    Ok(LinkTo::InList(source, tracks, i)) => self.play_from_link(&link, |app| {
                        app.queue_list = super::queue::QueueList::of(&source);
                        app.queue_source = Some(source);
                        app.play_list(tracks, i);
                    }),
                }
            }
            // Unless something else was asked to play meanwhile; shuffled as last asked. A Play
            // asked first takes the first answer, and a queue ask after it the next.
            Resp::PlayQueue { target, title, tracks } => {
                if let Some((p, shuffled)) = &self.play_pending
                    && *p == target
                {
                    let shuffled = *shuffled;
                    self.played_title = Some((target.clone(), title));
                    self.queue_list = super::queue::QueueList::of(&target);
                    self.queue_source = Some(target);
                    if shuffled {
                        self.play_shuffled(tracks, None);
                    } else {
                        self.play_list(tracks, 0);
                    }
                } else if let Some(i) = self.queue_pending.iter().position(|(p, _)| *p == target) {
                    let (_, next) = self.queue_pending.remove(i);
                    self.queue_tracks(tracks, next);
                }
            }
            Resp::Liked { video_id, like, other } => {
                if !self.unliking_soon(&video_id) {
                    self.ratings.confirm(
                        &video_id,
                        if like { crate::ytm::SongRating::Like } else { crate::ytm::SongRating::Indifferent },
                    );
                    self.lists.edits.confirm_likes(std::slice::from_ref(&video_id), &[]);
                    if like {
                        self.liked.insert(video_id);
                    } else {
                        self.liked.remove(&video_id);
                    }
                }
                self.other_half_unliked(other);
            }
            Resp::Disliked { video_id, skip_generation, ok } => {
                let id = std::slice::from_ref(&video_id);
                if ok {
                    self.ratings.confirm(&video_id, crate::ytm::SongRating::Dislike);
                    self.lists.edits.confirm_likes(id, &[]);
                    if self.rating_settings.dislike_notices {
                        self.toast(crate::tr!("status-disliked"));
                    }
                    let rated = Some(video_id.as_str());
                    if self.rating_settings.skip_disliked
                        && skip_generation == Some(self.generation)
                        && (self.current_id() == rated || self.playing_id() == rated)
                    {
                        self.skip_disliked();
                    }
                } else {
                    self.lists.edits.confirm_likes(&[], id);
                    self.request_liked(true);
                    self.toast(crate::tr!("status-dislike-failed"));
                }
            }
            Resp::RatingRemoved { video_id, was_disliked, ok, other } => {
                if ok {
                    self.ratings.confirm(&video_id, crate::ytm::SongRating::Indifferent);
                    if was_disliked {
                        if self.rating_settings.dislike_notices {
                            self.toast(crate::tr!("status-undisliked"));
                        }
                    } else {
                        self.liked.remove(&video_id);
                        // Keep the `EDIT_LAG` unlike guard active (NEVER `forget_like_edit` +
                        // immediate stale `VLLM` reload!) so YouTube's eventual consistency
                        // cannot resurrect the unliked track and force a 2nd unlike click.
                        self.lists.edits.confirm_likes(std::slice::from_ref(&video_id), &[]);
                        if self.lists.remove_local_like(&video_id) {
                            self.save_local_likes();
                        }
                        if let Some(c) = self.lists.collection_mut(super::LIKED_MUSIC)
                            && let Some(pos) = c.tracks.iter().position(|t| t.id == video_id)
                        {
                            c.remove_rows(&[pos]);
                        }
                        self.other_half_unliked(other);
                    }
                } else {
                    if !was_disliked {
                        self.ratings.invalidate(&video_id);
                        self.lists.edits.confirm_likes(&[], std::slice::from_ref(&video_id));
                        self.request_liked(true);
                    }
                    self.toast(if was_disliked { crate::tr!("status-undislike-failed") } else { crate::tr!("status-unlike-failed") });
                }
            }
            Resp::SongRating { video_id, round, rating } => {
                // Never let a stale YouTube `next` read overwrite a recent local like or unlike!
                let stale_like = rating == Some(crate::ytm::SongRating::Like)
                    && (self.unliking_soon(&video_id) || self.lists.edits.has_pending_unlike(&video_id));
                let stale_unlike = matches!(rating, Some(crate::ytm::SongRating::Indifferent | crate::ytm::SongRating::Dislike))
                    && self.lists.edits.has_pending_like(&video_id);
                if stale_like || stale_unlike {
                    self.ratings.discard_round(round);
                    return;
                }
                self.ratings.finish(video_id.clone(), round, rating, now);
                match rating {
                    // Sync confirmed YouTube likes (e.g. MVs liked on YouTube that VLLM omits)
                    // directly into local Liked Music so hearts and "Bài hát đã thích" stay 100% consistent.
                    Some(crate::ytm::SongRating::Like)
                        if self.logged_in && !self.liked.contains(&video_id) =>
                    {
                        if let Some(track) = self.find_known_track(&video_id).filter(|t| !t.title.is_empty()) {
                            self.liked.insert(video_id.clone());
                            if self.lists.add_local_like(track.clone()) {
                                self.save_local_likes();
                            }
                            if let Some(c) = self.lists.collection_mut(super::LIKED_MUSIC)
                                && !c.tracks.iter().any(|x| x.id == track.id)
                            {
                                c.tracks.insert(0, track);
                                c.set_ids.insert(0, None);
                                c.count = c.count.map(|n| n.max(c.tracks.len() as u64));
                            }
                        }
                    }
                    // If a song was unliked/disliked outside Muziz on YouTube, cleanly drop any
                    // locally merged copy so unlikes never linger as stale ghosts.
                    Some(crate::ytm::SongRating::Indifferent | crate::ytm::SongRating::Dislike) => {
                        if self.lists.remove_local_like(&video_id) {
                            self.save_local_likes();
                            if let Some(c) = self.lists.collection_mut(super::LIKED_MUSIC)
                                && let Some(pos) = c.tracks.iter().position(|t| t.id == video_id)
                                && c.set_ids.get(pos).is_none_or(Option::is_none)
                            {
                                c.remove_rows(&[pos]);
                                self.liked.remove(&video_id);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Resp::QuickPicksMore { seed, tracks } => {
                if let Some(h) = &mut self.home {
                    h.picks_loading = false;
                    if let Some(shelf) = crate::model::quick_picks(&h.shelves, self.locale.hl).map(|i| &mut h.shelves[i])
                        && let ShelfKind::Songs { tracks: picks, .. } = &mut shelf.kind
                        && picks.iter().any(|t| t.id == seed)
                    {
                        h.picks_expanded = true;
                        let mut seen: HashSet<String> = picks.iter().map(|t| t.id.clone()).collect();
                        picks.extend(tracks.into_iter().filter(|t| seen.insert(t.id.clone())).take(24));
                    }
                }
            }
            Resp::LikeProgress { taken, done, total, like } => {
                let confirmed = if like { crate::ytm::SongRating::Like } else { crate::ytm::SongRating::Indifferent };
                for id in &taken {
                    self.ratings.confirm(id, confirmed);
                }
                if done == 0 {
                    // A Spotify transfer is adding to Liked Music (maybe paused): this waits for it.
                    self.toast(crate::tr!("status-waiting-transfer"));
                } else if total > 1 && done < total && (like || self.rating_settings.unlike_notices) {
                    let mut note = if like {
                        crate::tr!("status-liking-progress", done = done, total = total)
                    } else {
                        crate::tr!("status-unliking-progress", done = done, total = total)
                    };
                    if self.backend.api().limited() {
                        note.push(' ');
                        note.push_str(crate::tr!("transfer-rate-limited"));
                    }
                    self.toast(note);
                }
            }
            Resp::LikedMany { video_ids, failed, like, others } => {
                let confirmed = if like { crate::ytm::SongRating::Like } else { crate::ytm::SongRating::Indifferent };
                for id in &video_ids {
                    if !self.unliking_soon(id) {
                        self.ratings.confirm(id, confirmed);
                    }
                }
                self.on_liked_many(video_ids, failed, like);
                self.other_half_unliked(others);
            }
            Resp::PlaylistCreated { id, songs } => {
                self.request_library();
                self.toast(match songs {
                    0 => crate::tr!("status-playlist-created").to_owned(),
                    n => crate::tr!("status-new-playlist-tracks", count = n),
                });
                self.go(Page::Playlist(id));
            }
            Resp::PlaylistChanged { id, change } => self.on_playlist_changed(id, change),
            Resp::LibrarySaved { target, save, ok, error } => {
                if let Some((revert_to, card)) = self.library_saves.finish(&target, save, ok) {
                    self.apply_library_save_local(&target, revert_to, card);
                    if let Some(err) = error {
                        let op = if save { crate::tr!("ui-save-library") } else { crate::tr!("ui-remove-library") };
                        self.toast(crate::tr!("backend-error", operation = op, error = err.as_str()));
                    }
                } else if ok {
                    let msg = if save { crate::tr!("status-library-saved") } else { crate::tr!("status-library-removed") };
                    self.toast(msg);
                    if matches!(target, Target::Song(_)) && self.lists.known(crate::ytm::LIBRARY_SONGS) {
                        self.load_list(crate::ytm::LIBRARY_SONGS, false, true);
                    }
                    self.request_library();
                }
            }
            Resp::Subscribed { channel_id, on, ok } => {
                // As it now stands, over a reload fetched before the change.
                let now = self.subscriptions.finish(&channel_id, on, ok);
                if let Some(a) = self.artist.as_mut().filter(|a| a.channel_id.as_deref() == Some(&channel_id)) {
                    a.subscribed = now;
                }
                // Library › Artists lists it now (or no longer).
                if ok {
                    self.request_library();
                }
                self.toast(match (ok, on) {
                    (true, true) => crate::tr!("ui-subscribed"),
                    (true, false) => crate::tr!("status-unsubscribed"),
                    (false, true) => crate::tr!("status-subscribe-failed"),
                    (false, false) => crate::tr!("status-unsubscribe-failed"),
                });
            }
            Resp::DeleteFailed { error } => {
                // It's still there: the library lists it again.
                self.request_library();
                self.toast(error);
            }
            Resp::RemoveFailed { id, video_ids, error } => {
                // Its songs are still there: they come back with a reload, and the song's
                // tick in the Add to playlist dialog with them.
                if let Some(Dialog::PickPlaylist { tracks, ticks, .. }) = &mut self.dialog
                    && tracks.first().is_some_and(|t| video_ids.contains(&t.id))
                {
                    ticks.put_back(&id);
                }
                self.removal_failed(&id);
                if self.lists.known(&id) {
                    self.load_list(&id, false, true);
                }
                self.toast(error);
            }
            Resp::AddedToPlaylist { id, video_ids, error: None } => {
                self.lists.edits.confirm_add(&id, &video_ids);
                self.on_playlist_changed(id, PlaylistChange::Added);
            }
            Resp::AlreadyInPlaylist { id, tracks } => self.already_in_playlist(id, tracks),
            Resp::PlaylistsWith { video_id, ids } => {
                if let Some(Dialog::PickPlaylist { tracks, ticks, .. }) = &mut self.dialog
                    && matches!(&tracks[..], [t] if t.id == video_id)
                {
                    ticks.answered(ids);
                }
            }
            Resp::AddedToPlaylist { id, video_ids, error: Some(e) } => {
                // Ticked in the Add to playlist dialog: not after all.
                if let Some(Dialog::PickPlaylist { tracks, ticks, .. }) = &mut self.dialog
                    && tracks.iter().any(|t| video_ids.contains(&t.id))
                {
                    ticks.on.remove(&id);
                }
                // Shown as added: out again, and a reload makes sure of the rest.
                self.lists.add_failed(&id, &video_ids);
                self.sync_card_count(&id);
                if self.lists.get(&id).is_some() {
                    self.load_list(&id, false, true);
                }
                self.on_error(e, None, false);
            }
            Resp::PlaylistMoved { id, move_id, ok } => {
                // Not for moves of an account or channel left since.
                if !ok && self.lists.awaiting_move(&id, move_id) {
                    self.toast(crate::tr!("status-playlist-move-failed"));
                }
                if let Some(s) = self.lists.move_answered(&id, move_id, ok) {
                    self.start_load(s);
                }
            }
            Resp::Credits { video_id, credits: found } => {
                if let Some(Dialog::SongInfo { track, credits }) = &mut self.dialog
                    && track.id == video_id
                {
                    *credits = found.map_or(SongCredits::Failed, SongCredits::Loaded);
                }
            }
            Resp::Collaboration(c) => {
                if let Some(Dialog::Collaborate { id, info, busy, .. }) = &mut self.dialog
                    && *id == c.playlist_id
                {
                    *info = Some(c);
                    *busy = false;
                }
            }
            Resp::PlayingAs { generation, listed, song } => {
                // For the track it was looked up for: joining a jam swaps the queue without a new play.
                if generation == self.generation
                    && self.current_id() == Some(listed.as_str())
                    && let Some(track) = self.current().cloned()
                {
                    let shown = match song {
                        // The song keeps the listed track's album and art when it has none.
                        Some(song) => {
                            if track.has_video() && !song.has_video() {
                                self.mv_intro_skipped = Some("Đã bỏ qua intro MV".to_owned());
                            }
                            let song = Track { album: song.album.or(track.album.clone()), thumbs: if song.thumbs.is_empty() { track.thumbs.clone() } else { song.thumbs }, ..song };
                            self.playing_as = Some(PlayingAs { generation, listed: track.id.clone(), song: song.clone() });
                            if !self.music_videos.contains_key(&song.id) {
                                self.music_videos.insert(song.id.clone(), None);
                                self.music_videos_pending.insert(song.id.clone());
                                self.backend.request(Req::MusicVideo(song.clone()));
                            }
                            song
                        }
                        None => {
                            self.playing_as = None;
                            track
                        }
                    };
                    self.resolve_pending_auto_video();
                    self.show_in_media(&shown);
                    self.refresh_lyrics(shown);
                }
            }
            Resp::StagedSong { generation, listed, song } => {
                if let Some(staged) = &mut self.staged
                    && staged.generation == generation
                    && staged.track.id == listed
                {
                    staged.song = Some(song);
                }
            }
            Resp::MusicVideo { song, video } => {
                self.music_videos_pending.remove(&song);
                self.music_videos.insert(song, video);
                self.resolve_pending_auto_video();
            }
            Resp::PlayError { generation, msg, offer_backup_at } => self.on_play_error(generation, msg, offer_backup_at),
            Resp::ServerQueue(q) => self.adopt_server_queue(q),
            Resp::Account { name, photo } => {
                self.account_name = name.or(self.account_name.take());
                self.account_avatar = photo.or(self.account_avatar.take());
            }
            Resp::Channels(c) => self.channels = Some(c),
            Resp::SwitchedChannel { page_id, epoch, error } => {
                let name = self.switching_to.take().unwrap_or_else(|| crate::tr!("status-another-channel").to_owned());
                match error {
                    Some(e) => self.toast(e),
                    None => {
                        // Everything reloads as after signing in, but it's the same sign-in
                        // with the same channels: only which one is used changed.
                        let channels = self.channels.take().map(|c| crate::backend::Channels { current: page_id, epoch, ..c });
                        let asked = self.channels_asked;
                        self.on_resp(Resp::LoggedIn(true), now);
                        (self.channels, self.channels_asked) = (channels, asked);
                        self.toast(crate::tr!("status-switched-channel", name = name.as_str()));
                    }
                }
            }
            Resp::LoggedIn(v) => self.on_logged_in(v, now),
            Resp::Error(e) => self.on_error(e, None, false),
            Resp::LoadFailed { load, failed } => match *failed {
                Resp::Offline => self.on_offline(Some(load)),
                Resp::Error(e) => self.on_error(e, Some(load), false),
                other => self.on_resp(other, now),
            },
            // Back: the page that couldn't load loads, as Try again would. Should it still
            // fail, the checks go on as far apart as they'd got.
            Resp::Reachable(true) if self.offline && self.load_failed => {
                let wait = self.online_wait;
                self.refresh();
                self.online_wait = wait;
            }
            Resp::Reachable(_) => {}
            Resp::Offline => self.on_offline(None),
        }
    }

    /// A new Uploads list. Picks are row numbers, so they go when the rows change.
    fn set_uploads(&mut self, t: Vec<Track>) {
        let ids = |t: &[Track]| t.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        if self.selection.page == Some(Page::Library(LibTab::Uploads)) && self.uploads.as_deref().map(ids) != Some(ids(&t)) {
            self.selection.clear();
        }
        self.uploads = Some(t);
    }

    fn on_offline(&mut self, load: Option<u64>) {
        // On Downloads already, it doesn't point there.
        let here = self.page == super::Page::Library(super::LibTab::Downloads);
        self.on_error(super::offline_text(here).to_owned(), load, true);
    }

    /// A search's next page: only into the results it was asked for, and only if that
    /// section still waits on the same token (a refresh or another query since, it's stale).
    fn more_search(&mut self, query: String, scope: Scope, section: SearchSection, token: String, tracks: Vec<Track>, continuation: Option<String>) {
        let found = match scope {
            Scope::Everywhere | Scope::Video => self.search.as_mut().filter(|r| r.query == query),
            _ => self.scoped.iter_mut().find(|r| r.query == query && r.scope == scope),
        };
        let Some(r) = found else { return };
        let (listed, loading, more) = match section {
            SearchSection::Songs => (&mut r.tracks, &mut r.tracks_more_loading, &mut r.tracks_more),
            SearchSection::Videos => (&mut r.videos, &mut r.videos_more_loading, &mut r.videos_more),
            SearchSection::Karaoke => return,
        };
        if more.as_deref() != Some(token.as_str()) {
            return;
        }
        *loading = false;
        // A page that points back at itself would be asked for again and again.
        *more = continuation.filter(|next| *next != token);
        // YouTube Music can repeat a row across pages; the list shows each song once.
        let mut seen: HashSet<String> = listed.iter().map(|t| t.id.clone()).collect();
        listed.extend(tracks.into_iter().filter(|t| seen.insert(t.id.clone())));
    }

    /// The home feed, replacing the one shown.
    fn on_home(&mut self, page: HomePage) {
        // Until the account menu answers (Req::Account).
        if self.account_avatar.is_none() {
            self.account_avatar = page.shelves.iter().find(|s| s.own).and_then(|s| s.strap_thumb.clone());
        }
        let mut chips = page.chips;
        // The feed marks the active mood itself; keep the bar when it doesn't send chips.
        if chips.is_empty() {
            chips = self.home.as_ref().map(|h| h.chips.clone()).unwrap_or_default();
        }
        // Hard-pin MY MUZIZ (Quick picks) to index 0 so it always anchors the top of Home,
        // even across refreshes, account feeds with Listen again / Speed dial, or mood filters.
        let mut shelves = page.shelves;
        if let Some(qp) = crate::model::quick_picks(&shelves, self.locale.hl) {
            if qp > 0 {
                let my_muziz = shelves.remove(qp);
                shelves.insert(0, my_muziz);
            }
        } else if let Some(prev_muziz) = self.home.as_ref().and_then(|h| {
            crate::model::quick_picks(&h.shelves, self.locale.hl).and_then(|i| h.shelves.get(i).cloned())
        }) {
            shelves.insert(0, prev_muziz);
        }
        self.home = Some(HomeState {
            chips,
            shelves,
            continuation: page.continuation,
            loading_more: None,
            picks_loading: false,
            picks_expanded: false,
        });
        self.home_loading = false;
        if !self.home_mood {
            self.home_fetched_at = Some(std::time::Instant::now());
        }
        if self.page == Page::Home {
            self.loading = false;
        }
        // Kept for the next launch, unless a mood filters it.
        if let Some(h) = self.home.as_ref().filter(|h| !self.home_mood && !h.shelves.is_empty() && !h.chips.iter().any(|c| c.selected)) {
            let cache = super::HomeCache { logged_in: self.logged_in, hl: self.locale.hl.to_owned(), gl: self.locale.gl.to_owned(), chips: h.chips.clone(), shelves: h.shelves.clone() };
            super::HomeCache::store(self.backend.data_dir(), Some(cache));
        }
        // Apple-style speculative background pre-warming: once Home is ready, silently warm
        // Explore in the background so the very first visit to Explore opens at 0ms.
        if !self.explore_prefetched && self.explore.is_none() && std::env::var_os("YTM_SMOKE").is_none() {
            self.explore_prefetched = true;
            self.backend.request(Req::Explore {
                preferred: self.preferred_artist_ids(),
                chart_country: self.chart_country.clone(),
            });
        }
    }

    /// Songs whose likes went along with their other versions': not liked here either.
    fn other_half_unliked(&mut self, ids: impl IntoIterator<Item = String>) {
        for id in ids {
            self.ratings.confirm(&id, crate::ytm::SongRating::Indifferent);
            self.liked.remove(&id);
            let removed_local = self.lists.remove_local_like(&id);
            let listed = self.opened(super::LIKED_MUSIC).and_then(|o| o.c.tracks.iter().find(|t| t.id == id).cloned());
            if let Some(t) = listed {
                self.set_liked(&[t], false);
                self.lists.edits.confirm_likes(std::slice::from_ref(&id), &[]);
            } else {
                // Still record a confirmed unlike edit so stale VLLM / SongRating cannot resurrect it.
                self.lists.edits.like(&id, false, None);
                self.lists.edits.confirm_likes(std::slice::from_ref(&id), &[]);
                if removed_local {
                    self.save_local_likes();
                }
            }
        }
    }

    /// A deleted song's row goes from Library › Downloads.
    fn drop_download_row(&mut self, id: &str) {
        let Some(list) = &mut self.downloads else { return };
        let Some(i) = list.iter().position(|t| t.id == id) else { return };
        list.remove(i);
        if self.selection.page == Some(Page::Library(LibTab::Downloads)) {
            // Its row goes, so the picks below it move up a row with their songs.
            let shift = |r: usize| match r {
                r if r == i => None,
                r if r > i => Some(r - 1),
                r => Some(r),
            };
            self.selection.rows = self.selection.rows.iter().filter_map(|&r| shift(r)).collect();
            self.selection.anchor = self.selection.anchor.and_then(shift);
        }
    }

    /// Library › Downloads read whole: every file looked at (disk work, so on a visit,
    /// not as each song lands).
    pub(super) fn read_downloads(&mut self) {
        // Counted first: a song saved meanwhile is taken on again next time, not missed.
        self.downloads_seen = crate::downloads::saves();
        self.downloads = Some(crate::downloads::all());
    }

    /// Library › Downloads takes on the songs saved since it was read, at the top, from
    /// the index (no look at the other files). New files come first, so the picked rows
    /// move: the same songs stay picked.
    fn reload_downloads(&mut self) {
        let Some(old) = self.downloads.take() else { return self.read_downloads() };
        let (seen, mut new) = crate::downloads::saved_since(self.downloads_seen);
        self.downloads_seen = seen;
        if new.is_empty() {
            self.downloads = Some(old);
            return;
        }
        let fresh: HashSet<String> = new.iter().map(|t| t.id.clone()).collect();
        new.extend(old.iter().filter(|t| !fresh.contains(&t.id)).cloned());
        if self.selection.page == Some(Page::Library(LibTab::Downloads)) {
            let id = |i: usize| old.get(i).map(|t| t.id.as_str());
            let at = |id: &str| new.iter().position(|t| t.id == id);
            let picked: HashSet<&str> = self.selection.rows.iter().filter_map(|&i| id(i)).collect();
            self.selection.rows = new.iter().enumerate().filter(|(_, t)| picked.contains(t.id.as_str())).map(|(i, _)| i).collect();
            self.selection.anchor = self.selection.anchor.and_then(id).and_then(at);
        }
        self.downloads = Some(new);
    }

    /// Downloads of albums, playlists and selections moved on. One toast as each starts
    /// and one as it ends, not one per song: their pages and Library › Downloads show
    /// how far they are.
    fn on_download_runs(&mut self, runs: Vec<crate::backend::DownloadRun>) {
        let mut notes = Vec::new();
        for r in &runs {
            if r.finished() {
                // A playlist kept downloaded catching up says so when it saved songs or one
                // failed for the first time, not each time it tries the same few again.
                if r.quiet {
                    let mut news = r.saved > 0;
                    for id in &r.failed_ids {
                        news |= self.kept_failed.insert(id.clone());
                    }
                    if !news {
                        continue;
                    }
                }
                notes.push(download_summary(r, &r.title));
            } else if !r.quiet && !self.download_runs.iter().any(|o| o.key == r.key) {
                let count = r.total - r.done;
                notes.push(if r.title.is_empty() {
                    crate::tr!("status-download-batch", count = count)
                } else {
                    crate::tr!("status-download-collection", title = r.title.as_str(), count = count)
                });
            }
        }
        // Lists that finished are looked at again for their "Downloaded".
        if runs.iter().any(|r| r.finished()) {
            self.all_downloaded.clear();
        }
        let saved = |rs: &[crate::backend::DownloadRun], key: &str| rs.iter().find(|r| r.key == key).map_or(0, |r| r.saved);
        let more = runs.iter().any(|r| r.saved > saved(&self.download_runs, &r.key));
        self.download_runs = runs.into_iter().filter(|r| !r.finished()).collect();
        if !notes.is_empty() {
            self.toast(notes.join(" \u{b7} "));
        }
        if more && self.page == Page::Library(LibTab::Downloads) {
            self.reload_downloads();
        }
    }

    /// Liking or unliking many songs at once has finished: `failed` are the ones YouTube
    /// Music refused.
    fn on_liked_many(&mut self, video_ids: Vec<String>, failed: Vec<String>, like: bool) {
        for id in &failed {
            self.ratings.invalidate(id);
        }
        log::debug!("like={like} answered: {} taken, {} refused {:?}", video_ids.len(), failed.len(), failed.iter().take(5).collect::<Vec<_>>());
        self.lists.edits.confirm_likes(&video_ids, &failed);
        // The refused ones come back as they were with a reload.
        if !failed.is_empty() {
            if like {
                let mut changed = false;
                for id in &failed {
                    changed |= self.lists.remove_local_like(id);
                }
                if changed {
                    self.save_local_likes();
                }
            }
            self.request_liked(true);
        }
        if !like && (!self.rating_settings.unlike_notices || video_ids.len() <= 1) && failed.is_empty() {
            return;
        }
        let count = video_ids.len();
        if count == 0 {
            let note = crate::tr!("status-like-refused");
            return self.toast(if failed.len() > 1 {
                format!("{}. {note}", crate::tr!("status-refused-count", count = failed.len()))
            } else {
                note.to_owned()
            });
        }
        let mut msg = if like { crate::tr!("status-like-success", count = count) } else { crate::tr!("likes-removed", count = count) };
        if !failed.is_empty() {
            msg += &format!(" · {}", crate::tr!("status-refused-count", count = failed.len()));
        }
        self.toast(msg);
    }

    /// Apply an acknowledged playlist change.
    fn on_playlist_changed(&mut self, id: String, change: PlaylistChange) {
        self.request_library();
        // A sort taken waits on, for the reload in its order; anything else ends it.
        match self.sorting.get_mut(&id) {
            Some(w) if change == PlaylistChange::Sorted => w.taken(),
            _ => {
                self.sorting.remove(&id);
            }
        }
        if change == PlaylistChange::Deleted {
            // Its load is dropped too, and the queue stops waiting for it.
            self.lists.forget(&id);
            // Kept downloaded, it would be loaded at every launch, and fail each time.
            self.cancel_kept_request(&id);
            self.kept_downloaded.retain(|k| *k != id);
            self.kept_asking.remove(&id);
            if self.queue.fill.as_ref().is_some_and(|f| f.id == id) {
                self.queue.fill = None;
            }
            self.leave_playlist(&id);
            self.forget_offline_playlist(&id);
        } else {
            if change == PlaylistChange::Removed {
                self.lists.edits.confirm_removal(&id);
            }
            // Kept for going back (or playing): reload it. What YouTube Music still
            // lists after a removal is dropped as it arrives.
            if self.lists.known(&id) {
                self.load_list(&id, false, true);
            }
        }
        let message = match change {
            // Their earlier toasts offer Undo.
            PlaylistChange::Removed | PlaylistChange::Deleted => return,
            PlaylistChange::Added => crate::tr!("status-playlist-added"),
            PlaylistChange::Updated => crate::tr!("status-playlist-updated"),
            PlaylistChange::Sorted => crate::tr!("status-playlist-sorted"),
            PlaylistChange::SortFailed => crate::tr!("status-playlist-sort-failed"),
        };
        self.toast(message);
    }

    /// A song couldn't play: skip it, or stop when skipping can't help.
    fn on_play_error(&mut self, generation: u64, msg: String, offer_backup_at: Option<Duration>) {
        if generation == self.generation {
            if offer_backup_at.is_some_and(|at| self.offer_backup_stream(at)) {
                return;
            }
            self.buffering = false;
            let title = self.current().map(|t| t.title.clone()).unwrap_or_default();
            let has_next = !self.queue.at_end() && self.queue.index.is_some();
            let age_restricted = msg.contains("age-restricted") || msg.contains("confirm your age");
            // Skipping can't help when the account is the problem: the rest of
            // an album like this needs it too. Stop on the song instead.
            if let Some(block) = account_block(&msg, self.logged_in) {
                self.skip_streak = 0;
                self.toast(match block {
                    AccountBlock::Premium => crate::tr!("status-play-premium", title = title.as_str()),
                    AccountBlock::SignIn => crate::tr!("status-play-sign-in", title = title.as_str()),
                });
                return;
            }
            let reason = if age_restricted { crate::tr!("status-age-restricted") } else { msg.as_str() };
            if has_next && self.skip_streak < MAX_SKIPS {
                // Don't stall the queue on one unplayable song.
                self.skip_streak += 1;
                self.toast(crate::tr!("status-skipped-track", title = title.as_str(), reason = reason));
                self.next();
            } else {
                self.skip_streak = 0;
                // The last song: radio's next songs, when they come, go on from it.
                self.ended = !has_next;
                self.toast(crate::tr!("status-track-failed", title = title.as_str(), reason = reason));
            }
        }
    }

    /// Signed in or out: what belonged to the last account goes, and the new one's home,
    /// library and likes load.
    fn on_logged_in(&mut self, v: bool, now: f64) {
        // An Undo made meanwhile was the last account's: it isn't sent as this one.
        self.undo = None;
        // So is a question about adding to its playlist.
        if matches!(self.dialog, Some(Dialog::ConfirmAddDuplicates { .. })) {
            self.dialog = None;
        }
        self.toast_after_unlike = None;
        self.ratings.reset();
        self.related.sync_account(self.backend.api().epoch());
        self.logged_in = v;
        super::saved::reset(v);
        self.switch_offline_playlists();
        self.channels = None;
        self.channels_asked = None;
        // Recent searches belong to the account.
        self.suggestions = Default::default();
        self.suggest_sel = None;
        self.forgetting = None;
        self.suggest_round += 1;
        self.forgets_pending = 0;
        self.suggest_due = Some(now);
        self.account_name = None;
        self.account_avatar = None;
        self.sidebar_cache = None;
        self.library = None;
        self.library_fetched_at = None;
        self.history = None;
        self.history_fetched_at = None;
        self.uploads = None;
        self.uploads_fetched_at = None;
        self.scoped.clear();
        self.search_cache.clear();
        self.search_fetched_at = None;
        // Whether it's subscribed is this account's (or channel's) to say.
        self.artist = None;
        self.artist_fetched_at = None;
        self.artist_cache.clear();
        self.explore_fetched_at = None;
        self.explore_prefetched = false;
        self.charts_loading = false;
        self.mood_cache.clear();
        self.mood_fetched_at = None;
        self.subscriptions = Default::default();
        self.library_saves = Default::default();
        // Your own playlists show differently (and private ones not at all) to another
        // account, and its likes aren't this one's.
        self.lists.clear();
        self.lists.edits = Default::default();
        self.liked.clear();
        // The playlists kept downloaded are the last account's (or channel's), maybe its
        // private ones: they aren't loaded for this one. What's downloaded stays.
        self.kept_downloaded.clear();
        for (_, pending) in self.kept_pending.drain() {
            pending.cancel();
        }
        self.kept_asking.clear();
        self.kept_followup.clear();
        self.download_confirmations.clear_kept();
        self.queue.fill = None;
        // What the queue was started from was the last account's: its Liked Music isn't
        // this one's, which has the same id.
        self.queue_source = None;
        self.queue_list = None;
        self.play_pending = None;
        self.queue_pending.clear();
        (self.link_pending, self.link_preview) = (None, None);
        // History, Uploads and a search's Library or Uploads tab went above: asked for again
        // with a new load, so the page waits for this account's and its failure shows.
        let scoped = matches!(&self.page, Page::Search(q) if matches!(self.scope_for(q), Scope::Library | Scope::Uploads));
        if self.page_list().is_some() || scoped || matches!(self.page, Page::Artist(_) | Page::Library(LibTab::History | LibTab::Uploads)) {
            self.refresh();
        }
        self.home = None;
        self.home_fetched_at = None;
        self.home_loading = true;
        self.home_mood = false;
        // The last account's: the next launch waits for this one's.
        super::HomeCache::store(self.backend.data_dir(), None);
        self.request_home(None);
        if v {
            self.load_local_likes();
            self.request_library();
            self.request_liked(false);
            self.backend.request(Req::Account);
        }
        self.toast(if v { crate::tr!("status-signed-in") } else { crate::tr!("status-signed-out") });
    }

    /// Whether the page is still waiting for its first data (never true once a cached copy is on screen).
    fn page_waiting(&self) -> bool {
        self.loading || (self.page == Page::Home && self.home_loading && self.home.is_none())
    }

    /// A request failed: what waited for it stops waiting, and the error shows. `load`: the
    /// load it was for (`Backend::request_load`), if a page's: a slow one for a page left
    /// meanwhile doesn't fail the page shown.
    fn on_error(&mut self, e: String, load: Option<u64>, offline: bool) {
        if let Some(Dialog::Collaborate { info, busy, .. }) = &mut self.dialog {
            *busy = false;
            // Nothing to show if it never loaded.
            if info.is_none() {
                self.dialog = None;
            }
        }
        let (page, home) = ends_waits(load, self.page_load, self.home_load, self.page == Page::Home);
        // A page still waiting for its first data shows a retry instead of loading forever.
        if page && self.page_waiting() {
            self.load_failed = true;
            self.offline = offline;
        }
        if page {
            self.loading = false;
        }
        self.charts_loading = false;
        if home {
            self.home_loading = false;
        }
        if let Some(h) = &mut self.home {
            h.loading_more = None;
            h.picks_loading = false;
        }
        self.toast(e);
    }
}

/// Which waits a failed request ends: the page shown's, and Home's. `load` is the page
/// load it was asked for, `page` the page shown's load, `home` the last Home request's;
/// that one is the page's too while Home is shown. One asked for without a load (a page
/// asked for again on a sign-in or a setting, an action) ends both, as any error did.
fn ends_waits(load: Option<u64>, page: u64, home: u64, on_home: bool) -> (bool, bool) {
    let Some(load) = load else { return (true, true) };
    let home = load == home;
    (load == page || (home && on_home), home)
}

#[cfg(test)]
mod ends_waits_tests {
    use super::ends_waits;

    #[test]
    fn only_the_page_own_load_fails_it() {
        // The page shown is load 5; Home was last asked for as load 3.
        assert_eq!(ends_waits(Some(5), 5, 3, false), (true, false));
        // A slow load for a page left meanwhile: the page shown keeps waiting for its own.
        assert_eq!(ends_waits(Some(4), 5, 3, false), (false, false));
        // Without a load (asked for again on a sign-in, say): it may be the page's own.
        assert_eq!(ends_waits(None, 5, 3, false), (true, true));
        // Home's own request stops Home's wait wherever you are, and fails Home if shown.
        assert_eq!(ends_waits(Some(3), 5, 3, false), (false, true));
        assert_eq!(ends_waits(Some(3), 5, 3, true), (true, true));
        // An older Home request, since asked again (a mood chip): the newer one counts.
        assert_eq!(ends_waits(Some(2), 5, 3, true), (false, false));
    }
}

/// Unplayable songs skipped in a row before playback stops.
const MAX_SKIPS: u32 = 3;

/// What a finished download of many songs did. A selection has an empty title.
fn download_summary(r: &crate::backend::DownloadRun, title: &str) -> String {
    let name = if title.is_empty() {
        String::new()
    } else {
        format!(" {}", crate::tr!("status-download-quoted-title", title = title))
    };
    let songs = crate::tr!("status-songs", count = r.saved);
    let mut msg = if r.cancelled {
        crate::tr!("status-download-stopped", name = name.as_str(), songs = songs.as_str())
    } else if r.saved == 0 && r.failed.is_empty() {
        return if title.is_empty() { crate::tr!("status-download-already").to_owned() } else { crate::tr!("status-download-name-already", title = title) };
    } else {
        crate::tr!("status-download-done", name = name.as_str(), songs = songs.as_str())
    };
    if r.skipped > 0 && !r.cancelled {
        msg += &format!(", {}", crate::tr!("status-download-already-count", count = r.skipped));
    }
    if !r.failed.is_empty() {
        let few: Vec<&str> = r.failed.iter().take(3).map(String::as_str).collect();
        let more = if r.failed.len() > 3 { ", …" } else { "" };
        let details = format!("{}{more}", few.join(", "));
        msg += &format!("; {}", crate::tr!("status-download-fail-count", count = r.failed.len(), details = details));
    }
    msg
}

#[cfg(test)]
mod download_summary_tests {
    use super::download_summary;
    use crate::backend::DownloadRun;

    fn run(saved: usize, skipped: usize, failed: &[&str], cancelled: bool) -> DownloadRun {
        let failed: Vec<String> = failed.iter().map(|s| s.to_string()).collect();
        DownloadRun { key: "PL1".into(), title: "Mix".into(), total: saved + failed.len(), done: saved + failed.len(), saved, skipped, failed, cancelled, ..Default::default() }
    }

    #[test]
    fn says_what_a_run_did() {
        let name = "Mix";
        assert_eq!(download_summary(&run(37, 3, &[], false), name), "Downloaded \u{201c}Mix\u{201d}: 37 songs, 3 already there");
        assert_eq!(download_summary(&run(0, 12, &[], false), name), "\u{201c}Mix\u{201d} is downloaded already");
        assert_eq!(download_summary(&run(0, 2, &[], false), ""), "Downloaded already");
        assert_eq!(download_summary(&run(5, 0, &[], true), name), "Stopped downloading \u{201c}Mix\u{201d}: 5 songs saved");
        assert_eq!(
            download_summary(&run(1, 0, &["A", "B", "C", "D"], false), ""),
            "Downloaded: 1 song; 4 couldn't be downloaded (A, B, C, …)"
        );
    }
}

/// When a song failed because of the account (Premium-only, or needs signing in),
/// the message to show instead of skipping: the rest of an album like that fails the
/// same way.
enum AccountBlock {
    Premium,
    SignIn,
}

fn account_block(msg: &str, logged_in: bool) -> Option<AccountBlock> {
    let m = msg.to_ascii_lowercase();
    if m.contains("premium") {
        Some(AccountBlock::Premium)
    } else if !logged_in && (m.contains("sign in") || m.contains("age-restricted") || m.contains("confirm your age")) {
        Some(AccountBlock::SignIn)
    } else {
        None
    }
}

#[cfg(test)]
mod account_block_tests {
    use super::account_block;

    #[test]
    fn account_errors_stop_instead_of_skipping() {
        assert!(account_block("sign in to play this song", false).is_some());
        assert!(account_block("sign in to play this song", true).is_none());
        assert!(account_block("This video is only available to Music Premium members", true).is_some());
        assert!(account_block("decode: end of stream", false).is_none());
    }
}
