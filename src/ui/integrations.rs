//! Discord, Last.fm, ListenBrainz, remote control, the system media controls, the app icon, updates and the tray.

use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::backend;

use super::{App, dev_var};

impl App {
    /// What's playing, as Discord would get it, paused or not.
    pub(super) fn discord_presence(&self) -> Option<crate::discord::Presence> {
        let t = self.playing_track()?;
        let now = crate::unix_ms() as i64;
        // In real time: a song at 2x is over in half its length.
        let speed = self.audio.status.speed() as f64;
        let start_ms = now - (self.audio.status.position().as_millis() as f64 / speed) as i64;
        let dur = (self.audio.status.duration_ms.load(Ordering::Relaxed) as f64 / speed) as i64;
        Some(crate::discord::Presence {
            video_id: t.id.clone(),
            title: t.title.clone(),
            artist: t.artist_line(),
            // Not an uploaded song's artist or album: only its uploader can open those.
            artist_id: t.first_artist_id().filter(|id| !crate::ytm::uploaded(id)).map(str::to_owned),
            album: t.album.as_ref().map(|a| a.name.clone()),
            album_id: t.album.as_ref().and_then(|a| a.id.clone()).filter(|id| !crate::ytm::uploaded(id)),
            art: backend::art_url(t),
            artist_pic: t.first_artist_id().and_then(|id| self.artist_pics.get(id).cloned().flatten()),
            app_icon: self.app_icon,
            start_ms,
            end_ms: (dur > 0).then_some(start_ms + dur),
            paused: !self.playing() || self.buffering,
            jam: self.jam.code().map(crate::jam::share_link),
        })
    }

    /// Mirror playback into Discord. Cheap enough to run every frame: it only sends when
    /// the card would look different, as on a new song, play/pause, a seek or new settings.
    pub(super) fn sync_discord(&mut self, _ctx: &egui::Context) {
        if self.discord.is_none() {
            return;
        }
        self.want_artist_pic();
        let Some(d) = &self.discord else { return };
        let prefs = &self.discord_prefs;
        let want = self.discord_presence().filter(|p| !p.paused || prefs.when_paused).map(|p| crate::discord::Card::new(&p, prefs));
        let same = match (&want, &self.discord_sent) {
            (Some(a), Some(b)) => a.same(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            d.set(want.clone());
            self.discord_sent = want;
        }
    }

    /// Look up the playing artist's picture once, when the card's badge shows it.
    fn want_artist_pic(&mut self) {
        let p = &self.discord_prefs;
        if p.badge != crate::discord::BadgeShows::Artist || !p.art || p.hide_details {
            return;
        }
        let Some(a) = self.playing_track().and_then(|t| t.artists.iter().find(|a| a.id.is_some())) else { return };
        let id = a.id.clone().unwrap_or_default();
        if !self.artist_pics.contains_key(&id) {
            let name = a.name.clone();
            self.artist_pics.insert(id.clone(), None);
            self.backend.request(backend::Req::ArtistPicture { id, name });
        }
    }

    /// The window's title, which the taskbar and Alt+Tab show: the current song, or the
    /// app's name with none. Named like a browser's picture in picture while the mini
    /// player is the video: Wayland lets no app put itself above others, but a KDE window
    /// rule for that title (and the app, ytm-rs) can.
    pub(super) fn sync_title(&mut self, ctx: &egui::Context) {
        let want = if self.mini.active() && super::mini::video_active() {
            crate::tr!("player-pip").to_owned()
        } else {
            window_title(self.current().map(|t| (t.title.as_str(), t.artist_line())))
        };
        if want != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want.clone()));
            self.window_title = want;
        }
    }

    /// A notification when a new song starts while the window is hidden, minimized or
    /// behind other windows (the mini player on show counts as seen). Not for the song
    /// picked in the app, nor the same song again (Repeat one).
    pub(super) fn sync_song_notification(&mut self, ctx: &egui::Context) {
        if !self.song_notifications || !self.playing() || self.buffering || !crate::notify::available() {
            return;
        }
        if self.notified.as_ref().is_some_and(|(g, _)| *g == self.generation) {
            return;
        }
        let Some(t) = self.current().cloned() else { return };
        let again = self.notified.as_ref().is_some_and(|(_, id)| *id == t.id);
        self.notified = Some((self.generation, t.id.clone()));
        let focused = ctx.input(|i| i.viewport().focused) != Some(false);
        let seen = !self.window_hidden && (focused || self.mini.showing());
        if again || seen {
            return;
        }
        if self.notifier.is_none() {
            self.notifier = crate::notify::Notifier::spawn();
        }
        let Some(n) = self.notifier.clone() else { return };
        let song = crate::notify::Song {
            title: t.title.clone(),
            artist: t.artist_line(),
            cover: None,
        };
        let (art, id, generation) = (backend::art_url(&t), t.id, self.generation);
        n.expect(generation);
        let dir = self.backend.data_dir().join("notification-cover");
        let http = self.backend.http();
        self.backend.spawn(async move {
            let cover = match art {
                Some(url) => async {
                    let bytes = http.get(&url).timeout(Duration::from_secs(5)).send().await?.error_for_status()?.bytes().await?;
                    // A new name per song: Windows keeps showing an older picture by its path.
                    let _ = std::fs::remove_dir_all(&dir);
                    std::fs::create_dir_all(&dir)?;
                    let path = dir.join(format!("{}.jpg", file_safe(&id)));
                    std::fs::write(&path, &bytes)?;
                    anyhow::Ok(path)
                }
                .await
                .inspect_err(|e| log::debug!("notification cover: {e:#}"))
                .ok(),
                None => None,
            };
            n.show(generation, crate::notify::Song { cover, ..song });
        });
    }

    /// Mirror playback to a Stream Deck plugin, and keep the socket open only while the
    /// setting is on. Cheap every frame: clients are told only when the snapshot changes.
    pub(super) fn sync_remote(&mut self, ctx: &egui::Context) {
        if !self.remote_enabled {
            if self.remote.is_running() {
                self.remote.stop();
            }
            return;
        }
        if !self.remote.is_running() {
            let wake = ctx.clone();
            self.remote.start(move || wake.request_repaint());
        }
        let track = self.playing_track();
        self.remote.publish(crate::remote::Snapshot {
            title: track.map(|t| t.title.clone()).unwrap_or_default(),
            artist: track.map(|t| t.artist_line()).unwrap_or_default(),
            album: track.and_then(|t| t.album.as_ref().map(|a| a.name.clone())),
            cover_url: track.and_then(backend::art_url),
            playing: self.playing(),
            liked: self.heard_liked(),
            disliked: track.is_some_and(|t| self.ratings.get(&t.id) == Some(crate::ytm::SongRating::Dislike)),
            repeat: match self.queue.repeat {
                super::Repeat::Off => crate::remote::RepeatMode::Off,
                super::Repeat::All => crate::remote::RepeatMode::All,
                super::Repeat::One => crate::remote::RepeatMode::One,
            },
            shuffle: self.queue.shuffled(),
            volume: (self.audio.volume() * 100.0).round() / 100.0,
            position: self.audio.status.position().as_secs(),
            duration: self.audio.status.duration().map(|d| d.as_secs()).unwrap_or(0),
        });
        // The window may be hidden, and nothing else would move the position along.
        if self.playing() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Tell Last.fm and ListenBrainz what's playing, and scrobble it once it has played
    /// half its length or 4 minutes (songs under 30 s don't count). Runs every frame, like
    /// Discord's.
    pub(super) fn sync_scrobbles(&mut self) {
        let result = self.lastfm_result.lock().unwrap().take();
        if let Some(r) = result {
            match r {
                Ok(name) => {
                    self.toast(crate::tr!("settings-lastfm-connected", name = name.as_str()));
                    // Only when nothing was listening already, so this play isn't sent twice.
                    if self.listenbrainz_user.is_none() {
                        self.scrobble = None;
                    }
                    self.lastfm_user = Some(name);
                }
                Err(e) => self.toast(crate::tr!("backend-error", operation = "Last.fm", error = e.to_string())),
            }
        }
        // Wait until the window shows, so the notice isn't spent in the tray.
        if !self.window_hidden && crate::lastfm::take_revoked() && self.lastfm_user.take().is_some() {
            self.toast(crate::tr!("settings-lastfm-signed-out"));
        }
        let result = self.listenbrainz_result.lock().unwrap().take();
        if let Some(r) = result {
            match r {
                Ok(name) => {
                    self.toast(crate::tr!("settings-listenbrainz-connected", name = name.as_str()));
                    if self.lastfm_user.is_none() {
                        self.scrobble = None;
                    }
                    self.listenbrainz_user = Some(name);
                    self.listenbrainz_token.clear();
                }
                Err(e) => self.toast(crate::tr!("backend-error", operation = "ListenBrainz", error = e.to_string())),
            }
        }
        let (lastfm, listenbrainz) = (self.lastfm_user.is_some(), self.listenbrainz_user.is_some());
        if !lastfm && !listenbrainz {
            return;
        }
        // A song's music video picked on its switch is still that song.
        let Some(t) = self.heard_song().filter(|_| self.playing() && !self.buffering) else { return };
        let pos = self.audio.status.position();
        let dur = Duration::from_millis(self.audio.status.duration_ms.load(Ordering::Relaxed));
        let now = crate::unix_secs() as i64;
        let play = crate::lastfm::Scrobble {
            artist: t.artists.first().map(|a| a.name.clone()).unwrap_or_default(),
            track: t.title.clone(),
            album: t.album.as_ref().map(|a| a.name.clone()),
            duration: (!dur.is_zero()).then_some(dur.as_secs() as u32),
            // When it started, in real time.
            timestamp: now - (pos.as_secs_f64() / self.audio.status.speed() as f64) as i64,
        };
        if play.artist.is_empty() {
            return;
        }
        let listen = crate::listenbrainz::Listen {
            artist: t.artist_line(),
            track: play.track.clone(),
            album: play.album.clone(),
            duration: play.duration,
            timestamp: play.timestamp,
            video_id: t.id.clone(),
        };
        let http = self.backend.http();
        let due = dur >= Duration::from_secs(30) && pos >= (dur / 2).min(Duration::from_secs(240));
        if self.scrobble.is_none_or(|(g, _)| g != self.generation) {
            // A play that starts past the mark (last session's song picked up, a long track
            // where it was left) was counted when it got there before.
            self.scrobble = Some((self.generation, due));
            if lastfm {
                self.backend.spawn(crate::lastfm::now_playing(&http, &play));
            }
            if listenbrainz {
                self.backend.spawn(crate::listenbrainz::now_playing(&http, &listen));
            }
            return;
        }
        if due && self.scrobble.is_some_and(|(_, done)| !done) {
            self.scrobble = Some((self.generation, true));
            if lastfm {
                self.backend.spawn(crate::lastfm::scrobble(&http, play));
            }
            if listenbrainz {
                self.backend.spawn(crate::listenbrainz::listen(&http, listen));
            }
        }
    }

    pub(super) fn lastfm_sign_in(&mut self) {
        if self.lastfm_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (busy, result, http, backend) = (self.lastfm_busy.clone(), self.lastfm_result.clone(), self.backend.http(), self.backend.clone());
        self.backend.spawn(async move {
            let r = crate::lastfm::sign_in(&http).await.map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            busy.store(false, Ordering::Relaxed);
            backend.wake();
        });
    }

    pub(super) fn lastfm_sign_out(&mut self) {
        crate::lastfm::sign_out();
        self.lastfm_user = None;
        if self.listenbrainz_user.is_none() {
            self.scrobble = None;
        }
    }

    /// Check the pasted token with the typed server (ListenBrainz when empty), then keep it.
    pub(super) fn listenbrainz_connect(&mut self) {
        if self.listenbrainz_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (server, token) = (self.listenbrainz_server.trim().to_owned(), self.listenbrainz_token.trim().to_owned());
        let (busy, result, http, backend) = (self.listenbrainz_busy.clone(), self.listenbrainz_result.clone(), self.backend.http(), self.backend.clone());
        self.backend.spawn(async move {
            let r = crate::listenbrainz::connect(&http, &server, &token).await.map_err(|e| format!("{e:#}"));
            *result.lock().unwrap() = Some(r);
            busy.store(false, Ordering::Relaxed);
            backend.wake();
        });
    }

    pub(super) fn listenbrainz_sign_out(&mut self) {
        crate::listenbrainz::sign_out();
        self.listenbrainz_user = None;
        if self.lastfm_user.is_none() {
            self.scrobble = None;
        }
    }

    /// Switch the window, tray and shortcuts to another icon.
    pub(crate) fn set_app_icon(&mut self, ctx: &egui::Context, id: &'static str) {
        if id == self.app_icon {
            return;
        }
        self.app_icon = id;
        let v = crate::appicon::get(id);
        crate::appicon::save(self.backend.data_dir(), id);
        if cfg!(windows) {
            crate::appicon::set_window_icon(v);
        } else if let Some(icon) = v.icon_data() {
            // winit ignores the window icon on macOS; the Dock takes the application's.
            #[cfg(target_os = "macos")]
            {
                let _ = ctx;
                crate::dock_icon::set(&icon);
            }
            #[cfg(not(target_os = "macos"))]
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
        }
        crate::appicon::sync_shortcuts(id, self.backend.data_dir());
        // `tray_window` makes it again with the new icon.
        self.tray = None;
        log::info!("app icon: {id}");
    }

    /// Automatic update checks: 8 seconds after launch, then every 6 hours.
    /// Downloads newer releases in the background with SHA-256 verification and stages
    /// them to install seamlessly on restart or exit.
    pub(super) fn tick_updates(&mut self, ctx: &egui::Context, now: f64) {
        use crate::update::{State, Updater};
        if self.updater.is_none() {
            let c = ctx.clone();
            self.updater = Some(Updater::new(self.backend.data_dir(), false, move || c.request_repaint()));
        }
        let Some(u) = self.updater.clone() else { return };
        let state = u.state();
        let next = match &state {
            State::RateLimited { until } => now + until.saturating_duration_since(std::time::Instant::now()).as_secs_f64(),
            _ => self.update_checked.map_or(8.0, |t| t + 6.0 * 3600.0),
        };
        let due = now >= next && !matches!(state, State::Checking | State::Downloading { .. } | State::Ready { .. });
        let enabled = self.auto_update
            && updatable()
            && dev_var("YTM_BACKGROUND").is_none_or(|_| dev_var("YTM_UPDATE_FORCE").is_some() || dev_var("YTM_UPDATE_FEED").is_some());
        if enabled && due {
            self.update_checked = Some(now);
            u.check();
        } else if enabled && !matches!(state, State::Ready { .. }) {
            let wait = (next - now).clamp(0.5, 3600.0) + 0.1;
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }

        if self.update_manual_check {
            match &state {
                State::UpToDate => {
                    self.update_manual_check = false;
                    let ver = crate::update::display_version();
                    self.toast(format!("Muziz đang ở phiên bản mới nhất (v{ver})"));
                }
                State::Failed(err) => {
                    self.update_manual_check = false;
                    self.toast(format!("Không thể kiểm tra cập nhật: {err}"));
                }
                State::RateLimited { .. } => {
                    self.update_manual_check = false;
                    self.toast("GitHub tạm giới hạn kiểm tra cập nhật, sẽ thử lại sau".to_owned());
                }
                State::Ready { version, .. } => {
                    self.update_manual_check = false;
                    self.update_announced = true;
                    self.toast(format!("Đã tải xong Muziz v{version} — bấm Khởi động lại để cập nhật"));
                }
                State::Available { version, .. } => {
                    self.update_manual_check = false;
                    self.update_announced = true;
                    self.toast(format!("Đã có Muziz v{version} mới — bấm để tải về"));
                }
                _ => {}
            }
        } else if !self.update_announced {
            match &state {
                State::Ready { version, .. } => {
                    self.update_announced = true;
                    self.toast(format!("Muziz v{version} đã sẵn sàng — bấm Khởi động lại để cập nhật"));
                }
                State::Available { version, .. } => {
                    self.update_announced = true;
                    self.toast(format!("Đã có Muziz v{version} mới trên GitHub"));
                }
                _ => {}
            }
        }
    }

    /// Manually check GitHub Releases for a newer Muziz build right now.
    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        if self.updater.is_none() {
            let c = ctx.clone();
            self.updater = Some(crate::update::Updater::new(self.backend.data_dir(), false, move || c.request_repaint()));
        }
        if let Some(u) = &self.updater {
            self.update_manual_check = true;
            self.update_checked = Some(ctx.input(|i| i.time));
            u.check();
        }
    }

    /// Close the app so the downloaded update installs, then relaunch it.
    pub(super) fn restart_to_update(&mut self, ctx: &egui::Context) {
        self.restart_for_update = true;
        self.quit(ctx);
    }

    /// Close and start again, e.g. so a new proxy setting takes effect.
    pub(super) fn restart(&mut self, ctx: &egui::Context) {
        self.restart_app = true;
        self.quit(ctx);
    }

    /// Settings › General › Open when you sign in. The system's entry is written again
    /// for every choice but Off, so it starts this copy; how it opens is read at launch.
    pub(super) fn set_autostart(&mut self, start: crate::autostart::Start) {
        use crate::autostart::Start;
        match crate::autostart::set(start != Start::Off) {
            Ok(()) => {
                self.autostart = start;
                self.autostart_error = None;
            }
            Err(e) => {
                log::warn!("open when signing in: {e:#}");
                self.autostart_error = Some(crate::tr!("settings-autostart-failed", error = format!("{e:#}")));
            }
        }
    }

    /// Close the app for real.
    pub(super) fn quit(&mut self, ctx: &egui::Context) {
        self.exiting = true;
        crate::fullscreen::shutdown();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Always exit completely when closing the app — never hide to tray or keep running in the background.
    pub(super) fn tray_window(&mut self, ctx: &egui::Context, _frame: &eframe::Frame) {
        self.close_to_tray = false;
        if self.tray.is_some() {
            self.tray = None;
        }
        if self.in_tray && !self.exiting {
            self.in_tray = false;
        }
        if let Some(_start) = self.start_hidden.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.exiting = true;
            crate::fullscreen::shutdown();
        }
    }

    /// macOS: red close button, ⌘W, and ⌘Q all quit the app completely (no hidden background running).
    #[cfg(target_os = "macos")]
    pub(super) fn mac_window(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.exiting = true;
            crate::fullscreen::shutdown();
        }
        for cmd in crate::macos::take() {
            match cmd {
                crate::macos::Cmd::Settings => {
                    if self.mini.target() {
                        self.mini.request(false);
                        ctx.request_repaint();
                    }
                    self.show_window(ctx);
                    self.go(super::Page::Settings);
                }
                crate::macos::Cmd::Close => {
                    if self.mini.target() {
                        self.actions.push(super::Action::Mini(false));
                        ctx.request_repaint();
                    } else {
                        self.quit(ctx);
                    }
                }
                crate::macos::Cmd::Reopen => self.show_window(ctx),
                crate::macos::Cmd::Quit => self.quit(ctx),
            }
        }
    }

    /// The window back for the tray's Show or a later launch. Wayland ignores Visible,
    /// un-minimizing and Focus, so there it can only ask for attention (see `tray_window`).
    pub(super) fn bring_back(&mut self, ctx: &egui::Context, wayland: bool) {
        if wayland {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        } else {
            self.in_tray = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The system-wide shortcut for the window: in front, it goes to the tray (with the
    /// tray icon on) or the taskbar; hidden, minimized or behind another app, it comes
    /// to the front.
    pub(super) fn toggle_window(&mut self, ctx: &egui::Context) {
        let (focused, minimized) = ctx.input(|i| (i.viewport().focused, i.viewport().minimized));
        if self.in_tray || minimized == Some(true) || focused != Some(true) {
            return self.show_window(ctx);
        }
        if self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.in_tray = true;
            self.tray_left_focus = false;
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    /// Hidden (minimized or in the tray) for a while: give back the memory that only
    /// drawing needs. The pictures' textures and their downloaded copies go, the blur's
    /// textures shrink, then Windows is asked to page out what's left unused. Shown again,
    /// the covers come back from the disk cache. `YTM_TRIM_AFTER=<secs>` changes the wait.
    /// Not while the song-recognition card is up: it's a window of its own, shown with the
    /// app's hidden, and its cover would go blank.
    pub(super) fn trim_hidden(&mut self, ctx: &egui::Context) {
        if !self.window_hidden || self.recognize.phase().is_some() {
            self.hidden_since = None;
            self.trim = super::Trim::No;
            return;
        }
        // Not the pass's time: no pass runs for a minimized window, so that one stands still.
        let since = *self.hidden_since.get_or_insert_with(std::time::Instant::now);
        match self.trim {
            super::Trim::No => {
                let after = dev_var("YTM_TRIM_AFTER").and_then(|v| v.parse().ok()).unwrap_or(crate::trim::AFTER.as_secs_f64());
                let left = after - since.elapsed().as_secs_f64();
                if left > 0.0 {
                    ctx.request_repaint_after(Duration::from_secs_f64(left));
                    return;
                }
                ctx.forget_all_images();
                // eframe paints nothing for a minimized window, and the textures would only
                // go with the next painted frame: when it's back.
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                ctx.request_repaint();
                self.trim = super::Trim::Paint;
            }
            super::Trim::Page => {
                crate::trim::working_set();
                self.trim = super::Trim::Done;
            }
            super::Trim::Paint | super::Trim::Done => {}
        }
    }

    /// Bring the window back (from the tray, or minimized) and to the front.
    pub(super) fn show_window(&mut self, ctx: &egui::Context) {
        self.in_tray = false;
        self.focus_mini_switch_at = None;
        if self.focus_mini_active {
            self.focus_mini_active = false;
            self.focus_mini_interacted = false;
            self.mini.request(false);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Download the media controls' cover through our own client, into a file.
    pub(super) fn fetch_media_cover(&self, video_id: String, url: String) {
        let (slot, b) = (self.media_cover.clone(), self.backend.clone());
        let dir = self.backend.data_dir().join("media-cover");
        self.backend.spawn(async move {
            let res = async {
                let bytes = b.http().get(&url).send().await?.error_for_status()?.bytes().await?;
                // A new name per song, so Windows doesn't show a cached older cover.
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir)?;
                let path = dir.join(format!("{}.jpg", file_safe(&video_id)));
                std::fs::write(&path, &bytes)?;
                anyhow::Ok(path)
            }
            .await;
            match res {
                Ok(path) => {
                    *slot.lock().unwrap() = Some((video_id, format!("file://{}", path.display())));
                    b.wake();
                }
                Err(e) => log::debug!("media cover: {e:#}"),
            }
        });
    }
}

/// "Title – Artist" for a song, the app's name without one.
fn window_title(song: Option<(&str, String)>) -> String {
    match song {
        Some((title, artist)) if !artist.is_empty() => format!("{title} – {artist}"),
        Some((title, _)) if !title.is_empty() => title.to_owned(),
        _ => "Muziz".to_owned(),
    }
}

pub(super) fn is_wayland(frame: &eframe::Frame) -> bool {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    frame.display_handle().is_ok_and(|h| matches!(h.as_raw(), RawDisplayHandle::Wayland(_)))
}

#[cfg(test)]
fn hide_command(wayland: bool) -> egui::ViewportCommand {
    if wayland { egui::ViewportCommand::Minimized(true) } else { egui::ViewportCommand::Visible(false) }
}

#[cfg(test)]
fn back_from_tray(focused: bool, left_focus: &mut bool) -> bool {
    if !focused {
        *left_focus = true;
        return false;
    }
    std::mem::take(left_focus)
}

/// Whether this copy can check and update from GitHub Releases (installed app bundle,
/// portable build, AppImage, or package-manager copy; dev debug binaries stay quiet).
pub(super) fn updatable() -> bool {
    !cfg!(debug_assertions)
        && (crate::update::installed() || crate::update::portable_dir().is_some() || crate::update::packaged())
        || dev_var("YTM_UPDATE_FORCE").is_some()
        || dev_var("YTM_UPDATE_FEED").is_some()
}

/// A song's ID as a file name: only letters, digits, `-` and `_`, so one that isn't a
/// YouTube ID can't point outside the folder.
fn file_safe(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect()
}

/// Whether a tray click made `at` has waited out `wait` (the double-click time). Until
/// then it asks for a repaint when it will have, on every pass: one asked for in the pass
/// the tray's wake runs gets lost, as egui only passes on a delay shorter than the one
/// already due, and a paused app in the tray has nothing else to wake it (#661).
#[cfg(test)]
fn tray_click_due(ctx: &egui::Context, at: std::time::Instant, wait: std::time::Duration) -> bool {
    let left = wait.saturating_sub(at.elapsed());
    if !left.is_zero() {
        ctx.request_repaint_after(left);
    }
    left.is_zero()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The repaint delays egui asks the window for after the tray's wake, once an idle app
    /// (paused, in the tray) runs `pass` in the pass that sees the click and the ones after.
    fn asked_after_tray_wake(pass: impl Fn(&egui::Context, usize)) -> Vec<std::time::Duration> {
        use std::sync::{Arc, Mutex};
        let ctx = egui::Context::default();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let a = asked.clone();
        ctx.set_request_repaint_callback(move |info| a.lock().unwrap().push(info.delay));
        let run = |n| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| pass(ui.ctx(), n));
            out.textures_delta.clear();
        };
        // Settle until nothing asks for a repaint any more.
        for _ in 0..20 {
            asked.lock().unwrap().clear();
            run(usize::MAX);
            if asked.lock().unwrap().is_empty() {
                break;
            }
        }
        assert!(asked.lock().unwrap().is_empty(), "never idle");
        ctx.request_repaint();
        for n in 0..3 {
            run(n);
        }
        asked.lock().unwrap().clone()
    }

    /// A tray click waits out the double-click time before it plays or pauses, and the
    /// app has to be woken then even when nothing else repaints (paused, in the tray) (#661).
    #[test]
    fn a_waiting_tray_click_wakes_the_app_when_it_is_due() {
        let (at, wait) = (std::time::Instant::now(), std::time::Duration::from_secs(60));
        let asked = asked_after_tray_wake(|ctx, n| assert!(n == usize::MAX || !tray_click_due(ctx, at, wait)));
        assert!(asked.iter().any(|d| !d.is_zero() && *d <= wait), "asked: {asked:?}");
    }

    #[test]
    fn window_title_is_the_song() {
        assert_eq!(window_title(Some(("Get Lucky", "Daft Punk".to_owned()))), "Get Lucky – Daft Punk");
        assert_eq!(window_title(Some(("Get Lucky", String::new()))), "Get Lucky");
        assert_eq!(window_title(Some(("", String::new()))), "Muziz");
        assert_eq!(window_title(None), "Muziz");
    }

    #[test]
    fn wayland_minimizes_because_it_cannot_hide() {
        assert_eq!(hide_command(true), egui::ViewportCommand::Minimized(true));
        assert_eq!(hide_command(false), egui::ViewportCommand::Visible(false));
    }

    #[test]
    fn stays_in_tray_until_focus_is_lost_and_regained() {
        let mut left = false;
        // Still focused just after minimizing: not back yet.
        assert!(!back_from_tray(true, &mut left));
        assert!(!back_from_tray(false, &mut left));
        assert!(!back_from_tray(false, &mut left));
        assert!(back_from_tray(true, &mut left));
        // Once only.
        assert!(!back_from_tray(true, &mut left));
    }
}
