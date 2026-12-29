//! Playing the queue: starting songs, Next and Back, pausing and seeking, picking up
//! after a dropped download, SponsorBlock, the art and lyrics that follow a song, and
//! the session kept across launches and devices.

use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::audio::AudioCmd;
use crate::backend::{self, Req};
use crate::link::Link;
use crate::lyrics::Lyrics;
use crate::model::Track;

use super::queue::{Entry, QueueFill};
use super::{App, PlayingAs, Repeat, Session, Sleep, StagedNext, VideoChoice, lyric_prefs, widgets};

enum Start {
    Usual,
    Swap,
    Kept,
}

/// Whether a play shows video: the Song/Video switch's choice for it, or the "Show music
/// videos" setting.
fn video_on(setting: bool, choice: Option<bool>) -> bool {
    choice.unwrap_or(setting)
}

/// Whether playing the listed upload has something to put back: the other version was
/// `playing_as`, or a music video's song version is on show before `playing_as` caught up.
fn has_stand_in(playing_as: bool, song_on_show: bool) -> bool {
    playing_as || song_on_show
}

/// Whether a track has a song version to play in its place: "Songs not videos" allows one
/// and it's a music video.
fn has_song_version(play_songs: bool, music_video: bool) -> bool {
    play_songs && music_video
}

/// Whether a track plays as its song version: the switch chose Song, or the setting asks
/// for songs, and it has one.
fn as_song_version(play_songs: bool, setting: bool, choice: Option<bool>, music_video: bool) -> bool {
    has_song_version(play_songs, music_video) && !video_on(setting, choice)
}

/// Whether Now playing shows the Music/Video switch: shown ONLY when a real video exists
/// (either the track itself has video, its resolved stand-in has video, or a paired official
/// music video was found). Audio-only tracks (including external tracks resolved to an
/// audio-only YouTube stream) hide both Music and Video tabs completely.
pub(super) fn shows_video_switch(songs_only: bool, has_video: bool, playing_as_has_video: bool, song_video_found: bool) -> bool {
    has_video || playing_as_has_video || (!songs_only && song_video_found)
}

/// Default header tab choice: always start on Song (`false`), switching to Video (`true`)
/// only when explicitly chosen by the user for the current play.
pub(super) fn tab_video_picked(choice: Option<bool>) -> bool {
    choice.unwrap_or(false)
}

impl App {
    pub fn current(&self) -> Option<&Track> {
        self.queue.current()
    }

    /// The lyrics shown for the current song: the song's pick, then the listener's order.
    fn lyric_choice(&self) -> Option<&Lyrics> {
        let (id, set) = self.lyrics.as_ref()?;
        set.get(self.lyric_prefs.choose(id, set)?)
    }

    /// Lyrics have loaded, and no enabled source has any.
    pub(super) fn no_lyrics(&self) -> bool {
        self.lyrics.is_some() && self.lyric_choice().is_none()
    }

    /// Ask for romanization/translation of the shown source once, when they're switched on
    /// and some line needs one the lyrics don't ship.
    pub(super) fn request_lyric_extras(&mut self) {
        if !(self.show_roman || self.show_trans) {
            return;
        }
        let Some(l) = self.lyric_choice() else { return };
        let Some((id, _)) = &self.lyrics else { return };
        let target = self.lyric_prefs.target.clone();
        let want = (id.clone(), l.provider.key().to_owned(), target.clone());
        if self.extras_asked.as_ref() == Some(&want) {
            return;
        }
        let needs = l.lines.iter().any(|x| {
            !x.instrumental
                && !x.text.trim().is_empty()
                && ((self.show_roman && x.romanization.is_none() && crate::translate::non_latin(&x.text))
                    || (self.show_trans && lyric_prefs::shipped_translation(x, &target).is_none()))
        });
        let req = needs.then(|| Req::LyricsExtras {
            video_id: id.clone(),
            source: l.provider.key().to_owned(),
            lines: l.lines.iter().map(|x| if x.instrumental { String::new() } else { x.text.clone() }).collect(),
            lang: l.language.clone(),
            target,
        });
        self.extras_asked = Some(want);
        if let Some(r) = req {
            self.backend.request(r);
        }
    }

    pub(super) fn current_id(&self) -> Option<&str> {
        self.current().map(|t| t.id.as_str())
    }

    /// The song version standing in for the current music video, or the music video
    /// standing in for the current song. Only for the play it came with: a new play, or a
    /// queue that changed under it, leaves it behind.
    pub(super) fn playing_as(&self) -> Option<&Track> {
        self.playing_as.as_ref().filter(|p| p.generation == self.generation && self.current_id() == Some(p.listed.as_str())).map(|p| &p.song)
    }

    /// What actually plays: the current track, or the song version standing in for it.
    /// Lyrics, SponsorBlock, Last.fm, Discord, media controls and Now playing's actions go
    /// by this (timing, length and title are the upload's own); lists and the queue keep
    /// the track as listed.
    pub(super) fn playing_track(&self) -> Option<&Track> {
        self.playing_as().or(self.current())
    }

    /// The heart for what's playing. YouTube Music keeps a music video's like and its
    /// song's apart, so a liked music video keeps its heart while its song version plays.
    pub(super) fn heard_liked(&self) -> bool {
        [self.playing_as(), self.current()].into_iter().flatten().any(|t| self.liked.contains(&t.id))
    }

    pub(super) fn playing_id(&self) -> Option<&str> {
        self.playing_track().map(|t| t.id.as_str())
    }

    /// The ids a song's row or card lights up for, and a click on it pauses rather than
    /// restarts: the track as listed and the one standing in for it.
    pub(super) fn playing_song(&self) -> widgets::PlayingSong {
        let id = |t: Option<&Track>| t.map(|t| t.id.clone());
        widgets::PlayingSong([id(self.current()), id(self.playing_as())])
    }

    /// The song of what's playing, for scrobbles: the song version standing in for a
    /// music video, or the song a music video stands in for.
    pub(super) fn heard_song(&self) -> Option<&Track> {
        self.playing_as().filter(|t| !t.has_video()).or(self.current())
    }

    /// Play the current track as itself again, from where its stand-in is now: a music
    /// video rather than its song (a jam plays everyone the host's exact upload), or a
    /// song rather than its music video.
    pub(super) fn play_listed_upload(&mut self) {
        let video = self.current().is_some_and(Track::has_video);
        // A video track whose song version is on show has a stand-in even if `playing_as`
        // hasn't caught up with the selection yet (it is set when the play starts).
        let song_on_show = video && self.shown_video().is_none();
        if !has_stand_in(self.playing_as().is_some(), song_on_show) {
            return;
        }
        // The switch did something: its choice is for this play, the setting for the next.
        self.choose_video(video);
        let at = shifted(self.current_at(), -self.video_offset());
        self.playing_as = None;
        self.resume_as_song = false;
        if self.playing() || self.buffering {
            self.play_current_at(at, false);
        } else {
            self.resume_at = Some(at);
        }
    }

    /// The setting as the default for a new play: songs rather than their music videos.
    pub(super) fn allows_song_versions(&self) -> bool {
        self.play_songs && !self.show_video
    }

    fn wants_song_version(&self, t: &Track) -> bool {
        self.allows_song_versions() && t.music_video
    }

    /// `t`, when it's a music video to play as its song version.
    pub(super) fn song_of(&self, t: &Track) -> Option<Track> {
        (self.wants_song_version(t) || crate::model::is_external_id(&t.id)).then(|| t.clone())
    }

    /// The current track as its song version, following the switch's choice for this play
    /// before the setting.
    fn song_of_current(&self, t: &Track) -> Option<Track> {
        (as_song_version(self.play_songs, self.show_video, self.video_choice(), t.music_video) || crate::model::is_external_id(&t.id)).then(|| t.clone())
    }

    /// The Song/Video switch's choice for the current track, if one was picked this play.
    pub(super) fn video_choice(&self) -> Option<bool> {
        self.video_choice.as_ref().filter(|c| self.current_id() == Some(c.listed.as_str())).map(|c| c.video)
    }

    fn choose_video(&mut self, video: bool) {
        self.video_choice = self.current_id().map(|id| VideoChoice { listed: id.to_owned(), video });
    }

    /// Whether the current play shows video rather than its song: the switch's choice for
    /// it, or the setting.
    #[allow(dead_code)]
    fn video_on(&self) -> bool {
        video_on(self.show_video, self.video_choice())
    }

    pub(super) fn playing(&self) -> bool {
        self.audio.status.playing.load(Ordering::Relaxed)
    }

    /// Fetch the current song's art for the background and accent.
    pub(super) fn request_art(&mut self) {
        let Some(track) = self.current() else { return };
        if self.art_key.as_deref() == Some(track.id.as_str()) && !self.art_uncovered {
            return;
        }
        // Asked for without a cover too: the answer takes the song before's colours away.
        let (key, url) = (track.id.clone(), backend::art_url(track));
        self.backend.request(Req::Art { key, url });
    }

    pub(super) fn play_list(&mut self, tracks: Vec<Track>, start: usize) {
        self.play_list_filling(tracks, start, None);
    }

    /// `fill`: the queue is a playlist still coming in, and its other songs follow.
    pub(super) fn play_list_filling(&mut self, tracks: Vec<impl Into<Entry>>, start: usize, fill: Option<QueueFill>) {
        let tracks: Vec<Entry> = tracks.into_iter().map(Into::into).collect();
        // A song opened from a link, say: the next one that isn't explicit plays, if any.
        let hidden = tracks.get(start).is_some_and(|e| self.hide_explicit && e.track.explicit);
        let played = self.queue.replace_keeping_shuffle(tracks, start, fill);
        if hidden {
            self.toast(if played { crate::tr!("status-explicit-skipped") } else { crate::tr!("status-no-clean-tracks") });
        }
        self.start_queue(played, Start::Usual);
        if played {
            self.smart_mix();
        }
    }

    /// A kept playlist starts in its saved order even if shuffle was on.
    pub(super) fn play_offline_list(&mut self, tracks: Vec<Track>, start: usize) {
        let played = self.queue.replace(tracks, start, None);
        self.start_queue(played, Start::Kept);
    }

    /// Just `t`, for its radio to follow: the radio's order is its own, so shuffle goes off.
    pub(super) fn play_for_radio(&mut self, t: Track) {
        let played = self.queue.replace(vec![t], 0, None);
        self.start_queue(played, Start::Usual);
    }

    /// A radio after `t`, which plays first; `mix`: a list's own mix (`Action::Mix`) rather
    /// than `t`'s radio.
    pub(super) fn start_radio(&mut self, t: Track, mix: Option<String>) {
        if self.explicit_hidden(&t) {
            return;
        }
        // Radio from the song playing: it goes on playing, and the radio replaces what
        // was to come, as YouTube Music's Start radio does. Clicking its card (which
        // starts a song's radio) does the same rather than starting it over.
        let seed = if self.playing_song().is(&t.id) {
            let Some(cur) = self.queue.keep_current() else { return };
            self.queue_source = None;
            self.queue_list = None;
            cur
        } else {
            self.queue_source = None;
            self.queue_list = None;
            // Marked before the song starts, so its autoplay top-up doesn't ask for the
            // song's own radio in place of a list's mix.
            self.radio_pending = Some(self.radio_asks + 1);
            self.play_for_radio(t.clone());
            t
        };
        // Asked for even with a top-up still on its way, whose answer is then dropped: it
        // was for the queue this one replaces, and may be the song's radio, not the mix.
        self.ask_radio(seed, mix);
    }

    /// Ask for `seed`'s radio (or `mix`'s) for the queue, as the one now awaited.
    fn ask_radio(&mut self, seed: Track, mix: Option<String>) {
        self.radio_asks += 1;
        self.radio_pending = Some(self.radio_asks);
        self.backend.request(Req::Radio { song_of: self.song_of(&seed), seed: seed.id, smart: false, mix, ask: self.radio_asks });
    }

    /// Play `tracks` shuffled, with shuffle on; `fill` as for `play_list_filling`.
    pub(super) fn play_shuffled(&mut self, tracks: Vec<impl Into<Entry>>, fill: Option<QueueFill>) {
        let tracks: Vec<Entry> = tracks.into_iter().map(Into::into).collect();
        let hidden = self.hide_explicit && !tracks.is_empty() && tracks.iter().all(|e| e.track.explicit);
        let played = self.queue.replace_shuffled(tracks, fill);
        if hidden {
            self.toast(crate::tr!("status-no-clean-tracks"));
        }
        self.start_queue(played, Start::Usual);
        self.smart_mix();
    }

    /// Smart shuffle: with shuffle on, a radio from the song playing, to mix into the
    /// queue (see `Queue::mix_in`) when it comes.
    pub(super) fn smart_mix(&mut self) {
        if !self.smart_shuffle || !self.queue.shuffled() {
            return;
        }
        let Some(t) = self.current().cloned() else { return };
        self.smart_seed = Some(t.id.clone());
        self.backend.request(Req::Radio { song_of: self.song_of(&t), seed: t.id, smart: true, mix: None, ask: 0 });
    }

    /// The queue was replaced (`played`): its song starts.
    fn start_queue(&mut self, played: bool, start: Start) {
        if !played {
            return;
        }
        self.drop_pending_play();
        self.picked = true;
        self.recoveries = 0;
        // Its first song starts from the setting, not the switch's choice of before.
        self.video_choice = None;
        self.pending_auto_video = None;
        self.start_current(Duration::ZERO, true, start);
    }

    /// Whatever was about to play doesn't: something else does.
    pub(super) fn drop_pending_play(&mut self) {
        self.play_pending = None;
        self.offline_play_pending = None;
        self.link_pending.take_if(|l| matches!(l, Link::Song { .. }));
    }

    /// Put last session's queue back, paused at the saved position, without loading audio.
    pub(super) fn restore_session(&mut self, json: &str) {
        let Ok(s) = serde_json::from_str::<Session>(json) else { return };
        let Some(track) = s.queue.get(s.index).cloned() else { return };
        // It stopped on a song that's hidden now: nothing to pick up.
        if self.hide_explicit && track.explicit {
            return;
        }
        self.queue.adopt(s.queue, s.index, s.unshuffled);
        self.queue_list = s.list;
        self.queue.restore_mixed(s.mixed);
        let shown = s.playing_as.clone().unwrap_or_else(|| track.clone());
        self.playing_as = s.playing_as.map(|song| PlayingAs { generation: self.generation, listed: track.id.clone(), song });
        let dur = shown.duration.map_or(s.duration_ms, |d| d as u64 * 1000);
        self.audio.status.duration_ms.store(dur, Ordering::Relaxed);
        self.audio.status.position_ms.store(s.position_ms, Ordering::Relaxed);
        self.resume_at = Some(Duration::from_millis(s.position_ms));
        self.listened_at = s.listened_at;
        self.request_art();
        self.show_in_media(&shown);
        self.refresh_lyrics(shown);
    }

    /// Settings › Resume playback when the app opens: last session's song plays on, once,
    /// unless the app was opened with a link (see `logic`) or is in a Jam. A song that
    /// can't play takes the usual error path.
    pub(super) fn resume_on_open(&mut self) {
        if self.resume_at.is_none() || self.queue.index.is_none() {
            return;
        }
        log::info!("resuming last session's song on open");
        self.toggle();
    }

    /// Ask for the queue YouTube Music keeps across devices when the app starts and
    /// whenever its window comes back into focus with nothing playing, so a song
    /// started on the phone is here to carry on with.
    pub(super) fn sync_server_queue(&mut self, refocused: bool, now: f64) {
        if self.playing() {
            self.listened_at = crate::unix_secs();
        }
        let idle = !self.playing() && !self.buffering && self.smoke.is_none();
        let due = self.queue_checked.is_none_or(|t| refocused && now - t > 60.0);
        if self.pick_up_queue && self.logged_in && idle && due && std::env::var_os("YTM_SMOKE").is_none() {
            self.queue_checked = Some(now);
            self.backend.request(Req::ServerQueue);
        }
    }

    /// Take up what another device was playing, paused at its start like a restored
    /// session, when it played there after anything played here.
    pub(super) fn adopt_server_queue(&mut self, q: crate::ytm::ServerQueue) {
        let Some(track) = q.tracks.get(q.index).cloned() else { return };
        let idle = !self.playing() && !self.buffering;
        // A minute's slack: this app's own plays reach that queue too.
        let hidden = self.hide_explicit && track.explicit;
        if !self.pick_up_queue || !idle || hidden ||q.watched_at <= self.listened_at + 60 || self.current_id() == Some(track.id.as_str()) {
            return;
        }
        log::info!("picking up {} from another device ({} in its queue)", track.id, q.tracks.len());
        self.note_where_left();
        self.left_from = None;
        self.queue.adopt(q.tracks, q.index, None);
        self.ended = false;
        // Not a new play: an old song version mustn't come back with its video.
        self.playing_as = None;
        self.video_choice = None;
        self.pending_auto_video = None;
        self.queue_source = None;
        self.queue_list = None;
        self.listened_at = q.watched_at;
        self.audio.send(AudioCmd::Stop);
        self.hold_at_start(&track);
        self.toast(crate::tr!("status-track-from-device", title = track.title.as_str()));
    }

    /// `track` (the current one) waits at its start, paused, without loading audio: Play
    /// starts it as a new play.
    fn hold_at_start(&mut self, track: &Track) {
        self.audio.status.duration_ms.store(track.duration.map_or(0, |d| d as u64 * 1000), Ordering::Relaxed);
        self.audio.status.position_ms.store(0, Ordering::Relaxed);
        self.resume_at = Some(Duration::ZERO);
        self.resume_counts = true;
        self.request_art();
        self.show_in_media(track);
        self.backend.request(Req::Lyrics(track.clone()));
    }

    /// Set the sleep timer, or call it off with `None`.
    pub(super) fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        self.audio.status.stop_at_end.store(sleep == Some(Sleep::SongEnd), Ordering::Relaxed);
        self.audio.send(AudioCmd::SleepAt(match sleep {
            Some(Sleep::At { until, .. }) => Some(until),
            _ => None,
        }));
    }

    /// Every frame: a timer that has gone off pauses playback reliably (both audio thread & UI guard).
    pub(super) fn sync_sleep(&mut self) {
        match self.sleep {
            Some(Sleep::At { until, .. }) if until <= std::time::Instant::now() => {
                self.sleep = None;
                self.audio.status.stop_at_end.store(false, Ordering::Relaxed);
                self.audio.send(AudioCmd::SleepAt(None));
                if self.playing() {
                    self.audio.send(AudioCmd::Pause);
                }
                // The audio thread's pause doesn't hold back a song still loading: it would
                // start once it came. Call it off, to wait where it was for Play.
                if self.buffering {
                    let at = self.audio.status.position();
                    self.generation += 1;
                    self.audio.status.wanted_gen.store(self.generation, Ordering::Relaxed);
                    self.audio.send(AudioCmd::Stop);
                    self.seek_drag = None;
                    self.resume_counts = at.is_zero();
                    self.hold_interrupted_track(at);
                }
                self.toast("Đã tạm dừng theo hẹn giờ tắt");
            }
            _ => {}
        }
    }

    /// The song ran out with the sleep timer set to its end: the next song waits at its
    /// start, paused (on Repeat one, or at the end of the queue, this one does).
    pub(super) fn sleep_at_song_end(&mut self) {
        self.set_sleep(None);
        // At the end of what has come of a playlist still loading, `advance` marks the queue
        // to play on when the rest arrives: not while asleep, so this song waits instead.
        if !self.repeats_one() && !self.queue.advance() {
            self.queue.started();
        }
        self.playing_as = None;
        let Some(track) = self.current().cloned() else { return };
        self.hold_at_start(&track);
    }

    pub(super) fn session_json(&self) -> Option<String> {
        let (queue, index) = self.queue.saved()?;
        serde_json::to_string(&Session {
            queue,
            index,
            unshuffled: self.queue.saved_order(),
            mixed: self.queue.saved_mixed(),
            position_ms: self.audio.status.position().as_millis() as u64,
            duration_ms: self.audio.status.duration_ms.load(Ordering::Relaxed),
            listened_at: if self.playing() { crate::unix_secs() } else { self.listened_at },
            playing_as: self.playing_as().cloned(),
            list: self.queue_list.clone(),
        })
        .ok()
    }

    /// The song's download failed partway: pick it up where it stopped from a fresh
    /// stream, rather than letting it end early and skip to the next one. If that keeps
    /// failing, stay on the song, ready to resume from there.
    pub(super) fn recover(&mut self, at: Duration, failure: crate::stream::DownloadFailure) {
        const MAX_RECOVERIES: u32 = 3;
        let reason = failure.reason;
        if failure.offer_backup && self.offer_backup_stream(at) {
            log::warn!("playback interrupted at {at:?} ({reason}); offering the backup stream");
            return;
        }
        if self.recoveries < MAX_RECOVERIES {
            self.recoveries += 1;
            log::warn!("playback interrupted at {at:?} ({reason}); reopening (try {})", self.recoveries);
            self.play_current_at(at, false);
            return;
        }
        log::warn!("playback interrupted at {at:?} ({reason}); giving up");
        self.hold_interrupted_track(at);
        let title = self.current().map(|t| t.title.clone()).unwrap_or_default();
        self.toast(crate::tr!("status-track-disconnected", title = title.as_str()));
    }

    pub(super) fn offer_backup_stream(&mut self, at: Duration) -> bool {
        use super::BackupPrompt;
        if self.backup_stream || self.backup_prompt == BackupPrompt::Dismissed || self.current().is_none() {
            return false;
        }
        self.backup_prompt = BackupPrompt::Open;
        self.skip_streak = 0;
        self.recoveries = 0;
        self.audio.send(AudioCmd::Pause);
        self.hold_interrupted_track(at);
        true
    }

    pub(super) fn hold_interrupted_track(&mut self, at: Duration) {
        // Stop would also reset the position to 0:00.
        self.audio.status.position_ms.store(at.as_millis() as u64, Ordering::Relaxed);
        self.resume_at = Some(at);
        self.buffering = false;
    }

    pub(super) fn play_current(&mut self) {
        self.recoveries = 0;
        // A new play starts from the setting, not the switch's choice of before.
        self.video_choice = None;
        self.pending_auto_video = None;
        self.play_current_at(Duration::ZERO, true);
    }

    /// Start the current track, opened directly at `at` so nothing plays from 0:00 first.
    /// `report`: a new play for the account's history (not picking up last session's song).
    pub(super) fn play_current_at(&mut self, at: Duration, report: bool) {
        self.start_current(at, report, Start::Usual);
    }

    /// Look up any cached paired music video for `current` (falling back to the resolved
    /// YouTube track ID for external Apple Music / Spotify / Zing / Deezer / SoundCloud tracks).
    fn cached_music_video(&self, current: &Track) -> Option<&crate::ytm::MusicVideo> {
        let found = self
            .music_videos
            .get(&current.id)
            .and_then(Option::as_ref)
            .or_else(|| {
                self.playing_as()
                    .and_then(|p| self.music_videos.get(&p.id))
                    .and_then(Option::as_ref)
            })?;
        (!(self.hide_explicit && found.video.explicit)).then_some(found)
    }

    /// The video on show, when one is: the music video itself, or the song's paired music
    /// video when the Video tab is active (even while the Song audio plays seamlessly).
    pub(super) fn shown_video(&self) -> Option<&Track> {
        if !self.video_picked() {
            return None;
        }
        if let Some(t) = self.playing_track().filter(|t| t.has_video()) {
            return Some(t);
        }
        let t = self.current()?;
        if t.has_video() {
            return Some(t);
        }
        self.cached_music_video(t).map(|m| &m.video)
    }

    /// Milliseconds the currently shown video leads the active audio clock.
    pub(super) fn video_clock_offset_ms(&self) -> i64 {
        let Some(video) = self.shown_video() else { return 0 };
        let Some(audio) = self.playing_track() else { return 0 };
        if audio.id == video.id {
            return 0;
        }
        let Some(current) = self.current() else { return 0 };
        let from_yt = self
            .cached_music_video(current)
            .filter(|m| m.video.id == video.id)
            .map_or(0, |m| m.offset_ms);
        if from_yt != 0 {
            return from_yt;
        }
        if let Some(&pair_ms) = self.pair_offsets.get(&(video.id.clone(), audio.id.clone())) {
            return pair_ms;
        }
        self.mv_auto_offset
            .as_ref()
            .filter(|(id, _, _)| id == &video.id)
            .map_or(0, |(_, s, _)| (s * 1000.0).round() as i64)
    }

    /// Trigger background audio cross-correlation when the Video tab shows an MV (`mv_id`)
    /// paired with a different Studio Audio track (`playing_track().id`) that has no known offset yet.
    pub(super) fn ensure_pair_sync(&mut self, mv_id: &str) {
        let Some(audio_id) = self.playing_id().map(str::to_owned) else { return };
        if audio_id == mv_id || crate::model::is_external_id(mv_id) || crate::model::is_external_id(&audio_id) {
            return;
        }
        if self.video_clock_offset_ms() != 0 {
            return;
        }
        let key = (mv_id.to_owned(), audio_id.clone());
        if self.pair_sync_asked.contains(&key) {
            return;
        }
        if self.pair_sync_asked.len() >= 256 {
            self.pair_sync_asked.clear();
        }
        self.pair_sync_asked.insert(key);
        self.backend.request(Req::SyncPairOffset { mv_id: mv_id.to_owned(), studio_id: audio_id });
    }

    /// What the Song/Video switch shows picked: always defaults to Song (`false`) on every
    /// play so video tracks never auto-switch to the Video tab unless explicitly chosen.
    pub(super) fn video_picked(&self) -> bool {
        tab_video_picked(self.video_choice())
    }

    /// Switch between the Song and Video tabs seamlessly without stopping, reloading, or
    /// swapping the active audio stream so playback stays synchronized at the same volume.
    pub(super) fn switch_song_video_tab(&mut self, video: bool) {
        if self.current().is_none() {
            return;
        }
        self.pending_auto_video = None;
        if video {
            let has_real_video = self.current().is_some_and(Track::has_video)
                || self.playing_as().is_some_and(Track::has_video)
                || self.song_video().is_some();
            if !has_real_video {
                return;
            }
        }
        self.choose_video(video);
        if video {
            self.prefetch_upcoming_music_video();
            // When opening the Video tab on a restored paused session after cold launch,
            // pre-warm the audio stream in the background so pressing Play starts instantly
            // (and resolves any stalled CDN host before Play is even clicked).
            if self.resume_at.is_some()
                && let Some(t) = self.current().cloned()
            {
                let song_of = if self.playing_as().is_some() { None } else { self.song_of_current(&t) };
                let id = self.playing_as().map_or(t.id.clone(), |p| p.id.clone());
                self.backend.request(Req::Prefetch { video_id: id, song_of });
            }
        }
    }

    /// Proactively resolve the upcoming track's paired music video while the user is on the
    /// Video tab (or in fullscreen video) so track transitions stay on Video with zero flicker.
    pub(super) fn prefetch_upcoming_music_video(&mut self) {
        if !(self.video_picked() || self.pending_auto_video.is_some() || self.video_full) {
            return;
        }
        let Some(next) = self.queue.upcoming().cloned() else { return };
        if next.has_video() || crate::model::is_external_id(&next.id) || self.music_videos.contains_key(&next.id) {
            return;
        }
        if self.music_videos.len() >= 1000 {
            self.music_videos.clear();
            self.music_videos_pending.clear();
        }
        if let Some(id) = &next.stands_for {
            let video = Track { id: id.clone(), video: true, stands_for: None, ..next.clone() };
            self.music_videos.insert(next.id.clone(), Some(crate::ytm::MusicVideo { video, offset_ms: 0 }));
        } else {
            self.music_videos.insert(next.id.clone(), None);
            self.music_videos_pending.insert(next.id.clone());
            self.backend.request(Req::MusicVideo(next));
        }
    }

    /// After an automatic track transition while on the Video tab, keep the Video tab active
    /// if the incoming track has a playable video (native or paired MV); wait briefly if its
    /// video lookup is still in flight; otherwise fall back cleanly to the Music tab.
    pub(super) fn carry_video_tab_if_available(&mut self) {
        let Some(track) = self.current().cloned() else {
            self.pending_auto_video = None;
            return;
        };
        if track.has_video() || self.playing_as().is_some_and(Track::has_video) {
            self.pending_auto_video = None;
            self.choose_video(true);
            self.prefetch_upcoming_music_video();
            return;
        }
        if self.song_video().is_some() {
            self.pending_auto_video = None;
            self.choose_video(true);
            self.prefetch_upcoming_music_video();
            return;
        }
        let lookup_id = if crate::model::is_external_id(&track.id) {
            self.playing_as().filter(|p| !crate::model::is_external_id(&p.id)).map(|p| p.id.clone())
        } else {
            Some(track.id.clone())
        };
        let awaiting_resolution = lookup_id.as_ref().map_or(true, |id| self.music_videos_pending.contains(id));
        match auto_video_disposition(false, false, awaiting_resolution) {
            AutoVideoDisposition::StayVideo => {
                self.pending_auto_video = None;
                self.choose_video(true);
                self.prefetch_upcoming_music_video();
            }
            AutoVideoDisposition::AwaitLookup => {
                self.pending_auto_video = Some(track.id);
            }
            AutoVideoDisposition::FallbackMusic => {
                self.pending_auto_video = None;
                self.video_choice = None;
            }
        }
    }

    /// Re-evaluate an in-flight sticky Video tab transition once `Resp::PlayingAs` or
    /// `Resp::MusicVideo` arrives for the current track.
    pub(super) fn resolve_pending_auto_video(&mut self) {
        let Some(pending_id) = self.pending_auto_video.clone() else { return };
        if self.current_id() != Some(pending_id.as_str()) {
            self.pending_auto_video = None;
            return;
        }
        self.carry_video_tab_if_available();
    }

    /// Automatic track transition when a song finishes (or crossfades out): preserves default
    /// Music-tab priority when listening on Music, and stays on Video when currently on Video
    /// (falling back to Music only if the next track has no video).
    pub(super) fn auto_advance(&mut self, repeat_one: bool) {
        let stay_video = self.video_picked() || self.pending_auto_video.is_some();
        if repeat_one {
            self.play_current();
        } else {
            self.next();
        }
        if stay_video {
            self.carry_video_tab_if_available();
        }
    }

    /// The current song's music video, for its Song/Video switch. Asked for the first
    /// time it's wanted, once per song. For external tracks (Apple Music, Spotify, etc.),
    /// queries using the resolved YouTube Music song ID once available.
    pub(super) fn song_video(&mut self) -> Option<&crate::ytm::MusicVideo> {
        let t = self.current().filter(|t| !t.has_video())?.clone();
        let lookup = if crate::model::is_external_id(&t.id) {
            let resolved = self.playing_as().filter(|p| !p.has_video() && !crate::model::is_external_id(&p.id))?.clone();
            resolved
        } else {
            t.clone()
        };
        if !self.music_videos.contains_key(&lookup.id) {
            if self.music_videos.len() >= 1000 {
                self.music_videos.clear();
                self.music_videos_pending.clear();
            }
            if let Some(id) = &lookup.stands_for {
                // A video liked on YouTube, listed as its matched song: that video is its own.
                let video = Track { id: id.clone(), video: true, stands_for: None, ..lookup.clone() };
                self.music_videos.insert(lookup.id.clone(), Some(crate::ytm::MusicVideo { video, offset_ms: 0 }));
            } else {
                self.music_videos.insert(lookup.id.clone(), None);
                self.music_videos_pending.insert(lookup.id.clone());
                self.backend.request(Req::MusicVideo(lookup));
                return None;
            }
        }
        let current = self.current()?;
        self.cached_music_video(current)
    }

    /// Where the current track is: where it's to start from when it's waiting to (a
    /// switch made while paused), or the player's position.
    pub(super) fn current_at(&self) -> Duration {
        self.resume_at.unwrap_or_else(|| self.audio.status.position())
    }

    /// How far the music video playing for the current song runs ahead of the song.
    fn video_offset(&self) -> i64 {
        let (Some(song), Some(video)) = (self.current(), self.playing_as()) else { return 0 };
        self.music_videos.get(&song.id).and_then(Option::as_ref).filter(|m| m.video.id == video.id).map_or(0, |m| m.offset_ms)
    }

    /// From its video to its song version, at about the same place.
    pub(super) fn play_song_version(&mut self) {
        self.choose_video(false);
        // No song version to play (a liked video, "Songs not videos" off, a jam): Song just
        // hides the video, and the audio goes on.
        if !has_song_version(self.play_songs, self.current().is_some_and(|t| t.music_video)) {
            return;
        }
        let at = self.audio.status.position();
        if self.playing() || self.buffering {
            self.start_current(at, false, Start::Swap);
        } else {
            self.resume_at = Some(at);
            self.resume_as_song = true;
        }
    }

    /// From a song to its music video, at the same place in the song: the video stands
    /// in for it as a song version does for a video, so it's the same play.
    #[allow(dead_code)]
    pub(super) fn play_music_video(&mut self) {
        if self.playing_as().is_some() {
            return;
        }
        let Some(found) = self.song_video().cloned() else { return };
        let Some(listed) = self.current_id().map(str::to_owned) else { return };
        self.choose_video(true);
        let at = shifted(self.current_at(), found.offset_ms);
        self.playing_as = Some(PlayingAs { generation: self.generation, listed, song: found.video });
        if self.playing() || self.buffering {
            self.start_current(at, false, Start::Swap);
        } else {
            self.resume_at = Some(at);
        }
    }

    /// How far the playlist playing has got, for its Resume: not with a song that joined the
    /// queue after it (autoplay's, or one played next), nor shuffled, nor in a jam's shared
    /// queue.
    fn note_list_place(&mut self, id: &str) {
        if let Some(crate::model::Target::Playlist(list)) = &self.queue_source
            && !self.queue.plays_elsewhere()
            && !self.queue.shuffled()
        {
            self.left_lists.note(list, id);
        }
    }

    /// `Swap`: the same play going on as its song version or its music video, from `at`.
    fn start_current(&mut self, at: Duration, report: bool, start: Start) {
        let kept = matches!(start, Start::Kept);
        let swap = (std::mem::take(&mut self.resume_as_song) && !kept) || matches!(start, Start::Swap);
        let picked = std::mem::take(&mut self.picked) && std::env::var_os("YTM_SMOKE").is_none();
        self.note_where_left();
        // Noted again once it's playing: one that fails to start has got nowhere.
        self.left_from = None;
        let Some(track) = self.current().cloned() else { return };
        self.last_played_track = Some(track.clone());
        self.note_list_place(&track.id);
        // A link's time goes before where it was left (#597).
        let linked = if at.is_zero() && !swap && !kept { self.link_start(&track.id, track.duration) } else { None };
        // A long track picked again picks up where it was left (not in a jam, which plays
        // at the host's position). Come to by Next, the queue or radio, it starts over.
        let resumed = (linked.is_none() && picked && at.is_zero() && report && !swap).then(|| self.resume.at(&track.id)).flatten();
        let at = resumed.unwrap_or(at);
        // Picking up mid-song (a resume, a download that broke off): the position is the
        // song version's when one was playing, so that goes on; a music video stays one.
        // Likewise a song's music video.
        let carried = if kept || (at.is_zero() && !swap) { None } else { self.playing_as().cloned() };
        // A link's time is a new play starting partway in: no picking up, as from 0:00.
        let mut from = linked.unwrap_or(at);
        // When SponsorBlock is enabled and we already prefetched segments for this track,
        // start directly past any leading MV non-music intro so Automix crossfades cleanly
        // straight into the music instead of jumping mid-fade 100 ms later!
        let mut pre_skipped_intro = false;
        let plays_listed_directly = !crate::model::is_external_id(&track.id)
            && (carried.is_some() || self.song_of_current(&track).is_none());
        if self.sponsorblock && from.is_zero() && !swap && !kept && plays_listed_directly {
            let check_id = carried.as_ref().map(|s| s.id.as_str()).unwrap_or(track.id.as_str());
            if let Some(segs) = self.segments_cache.get(check_id) {
                let dur_opt = carried.as_ref().and_then(|s| s.duration).or(track.duration).map(f64::from);
                if let Some(intro) = segs
                    .iter()
                    .find(|s| s.start <= 2.0 && s.end > 1.5 && dur_opt.is_none_or(|d| s.fits(d) && s.end < d - 5.0))
                {
                    from = Duration::from_secs_f64(intro.end);
                    pre_skipped_intro = true;
                    log::info!("sponsorblock: pre-skipping intro 0.0–{:.1} s for Automix", intro.end);
                }
            }
        }
        self.queue.started();
        self.clear_staged();
        self.resume_at = None;
        self.resume_counts = false;
        self.ended = false;
        let before = self.generation;
        self.generation = self.alloc_generation();
        self.queue.expect_playback(self.generation);
        // The same play going on (a download that broke off, a video swapped for its song):
        // Last.fm and ListenBrainz have heard of it, and it may have been scrobbled.
        if !report
            && let Some((g, _)) = &mut self.scrobble
            && *g == before
        {
            *g = self.generation;
        }
        self.audio.status.wanted_gen.store(self.generation, Ordering::Relaxed);
        let shown = carried.clone().unwrap_or_else(|| track.clone());
        self.audio.status.duration_ms.store(shown.duration.map_or(0, |d| d as u64 * 1000), Ordering::Relaxed);
        // Natural endings (`handoff`) always crossfade when enabled; any manual track switch
        // (Next, Prev, Queue jump, or clicking a track in any list) crossfades too whenever
        // `crossfade_skips` is on, while same-track swaps and stream recovery cut cleanly.
        let do_handoff = should_handoff(self.handoff, self.crossfade_skips, swap, report);
        if do_handoff && self.crossfade {
            self.mascot.on_crossfade_transition();
        }
        self.audio.send(if do_handoff {
            AudioCmd::Handoff { auto_end: self.handoff }
        } else if from.is_zero() {
            AudioCmd::Stop
        } else {
            AudioCmd::StopAt(from)
        });
        self.audio.send(AudioCmd::Warm);
        self.buffering = true;
        self.seek_drag = None;
        // A carried song version goes with its music video, which plays if the song won't.
        // A kept row uses the current preference even when its play starts partway in.
        let song_of = if crate::model::is_external_id(&track.id) {
            Some(track.clone())
        } else if carried.is_none() && (at.is_zero() || swap || kept) {
            self.song_of_current(&track)
        } else {
            None
        };
        self.playing_as = carried.clone().map(|song| PlayingAs { generation: self.generation, listed: track.id.clone(), song });
        self.backend.request(Req::Play { video_id: track.id.clone(), generation: self.generation, at: from, report, song_of, song: carried.map(Box::new) });
        self.show_in_media(&shown);
        if let Some(m) = &mut self.media {
            m.start(from);
        }
        // Background art follows the track; lyrics and segments, what plays.
        self.request_art();
        self.refresh_lyrics(shown);
        if pre_skipped_intro {
            self.mv_intro_skipped = Some("Đã bỏ qua intro MV".to_owned());
        }
        self.sync_outro_lyric_end();
        self.sync_outro_sb_end();
        self.top_up();
        if let Some(at) = resumed {
            self.toast(crate::tr!("status-resumed-at", time = super::fmt_time(at.as_secs() as u32)));
        }
    }

    /// Where the track playing was left, for a long one to pick up from there next time.
    /// Not while it's still loading, which hasn't got anywhere yet, nor in a jam's guest,
    /// which plays at the host's position.
    pub(super) fn note_where_left(&mut self) {
        let Some(id) = self.left_from.clone() else { return };
        let at = self.current_at().as_secs() as u32;
        let duration = (self.audio.status.duration_ms.load(Ordering::Relaxed) / 1000) as u32;
        if self.buffering || duration == 0 {
            return;
        }
        if let Some(t) = self.last_played_track.take() {
            self.backend.record_listen(t, at, duration, false);
        }
        self.resume.note(&id, at, duration);
    }

    /// The track playing played to its end: it starts from the top next time.
    pub(super) fn left_at_end(&mut self) {
        if let Some(id) = self.left_from.take() {
            let duration = (self.audio.status.duration_ms.load(Ordering::Relaxed) / 1000) as u32;
            if let Some(t) = self.last_played_track.take().or_else(|| self.current().cloned()) {
                let d = duration.max(t.duration.unwrap_or(180));
                self.backend.record_listen(t, d, d, true);
            }
            self.resume.forget(&id);
        }
    }

    /// The playing track's title, artist and length for the system's media controls,
    /// with the listed track's art (what the app shows too).
    pub(super) fn show_in_media(&mut self, shown: &Track) {
        let Some(track) = self.current().cloned() else { return };
        let Some(m) = &mut self.media else { return };
        // Windows fetches a cover URL on its own, through its own proxy setting only.
        let by_url = matches!(crate::proxy::active(), crate::proxy::Setting::System);
        let art = backend::art_url(&track);
        m.set_track(&shown.title, &shown.artist_line(), shown.album.as_ref().map(|a| a.name.as_str()), art.as_deref().filter(|_| by_url), shown.duration);
        if !by_url && let Some(url) = art {
            self.fetch_media_cover(track.id.clone(), url);
        }
    }

    /// Lyrics and SponsorBlock segments for `playing`, which timing is its own.
    pub(super) fn refresh_lyrics(&mut self, playing: Track) {
        let is_video = playing.is_video_stream();
        let sync_track = playing.clone();
        self.lyrics = None;
        self.lyrics_extras = None;
        self.extras_asked = None;
        self.lyric_view.reset();
        self.video_lyric_view.reset();
        self.backend.request(Req::Lyrics(playing));
        self.segments = None;
        self.mv_intro_skipped = None;
        self.mv_auto_offset = None;
        self.mv_sync_asked = None;
        self.request_segments();
        // Start acoustic MV-to-Studio cross-correlation immediately in parallel when playing a
        // YouTube video directly, without waiting on SponsorBlock.
        if is_video && !crate::model::is_external_id(&sync_track.id) {
            self.mv_sync_asked = Some(sync_track.id.clone());
            self.backend.request(Req::SyncMvOffset { video_id: sync_track.id.clone(), track: sync_track });
        }
    }

    /// Keep the queue topped up so autoplay never stalls at the end; a playlist still
    /// coming in goes first.
    pub(super) fn top_up(&mut self) {
        if self.autoplay && self.radio_pending.is_none() && self.queue.fill.is_none() && self.queue.at_end() && self.queue.repeat != Repeat::All
            && let Some(t) = self.current().cloned()
        {
            self.ask_radio(t, None);
            self.radio_top_up = Some(self.radio_asks);
        }
    }

    pub(crate) fn set_eq(&self) {
        self.audio.set_eq(self.eq_on, &self.eq_gains, self.eq_no_clip);
    }

    pub(super) fn sync_tempo(&mut self) {
        let normal = !self.tempo_on;
        if !normal {
            self.transpose = self.transpose.max(crate::audio::tempo::lowest_semitones(self.speed, self.keep_pitch));
        }
        self.audio.set_speed(if normal { 1.0 } else { self.speed });
        self.audio.set_keep_pitch(self.keep_pitch);
        self.audio.set_pitch(if normal { 0 } else { self.transpose });
        self.audio.set_reverb(if normal { 0 } else { self.reverb }, self.reverb_room);
    }

    /// Speed, transpose or reverb moved off normal.
    pub(super) fn tempo_changed(&self) -> bool {
        (self.speed - 1.0).abs() > 0.001 || self.transpose != 0 || self.reverb > 0
    }

    /// Push Spatial Audio settings to the audio engine (automatically bypassed while Mono is on)
    /// and trigger shared AI MDX-Net vocal/instrumental separation for AI Object 3D spatialization.
    pub(super) fn sync_spatial(&mut self) {
        let mut effective = self.spatial;
        if self.stereo.mono {
            effective.enabled = false;
        }
        self.audio.set_spatial(effective);
        if effective.enabled {
            self.ensure_ai_sing_stem();
        } else if !self.sing.enabled || self.stereo.mono {
            self.ai_sing_asked = None;
            self.ai_sing_status = None;
            self.audio.set_sing_stem(0, None);
        }
    }

    /// Push AI Sound settings to the audio engine (click-free 30 ms glide).
    pub(super) fn sync_ai_sound(&self) {
        self.audio.set_ai_sound(self.ai_sound);
    }

    /// Push the current track's final synced lyric line end timestamp (ms) to the audio engine
    /// so Automix can launch right after the singer finishes into an instrumental outro.
    pub(super) fn sync_outro_lyric_end(&self) {
        let Some(playing_id) = self.playing_id() else {
            self.audio.set_outro_lyric_end(self.generation, None);
            return;
        };
        let end_ms = self
            .lyrics
            .as_ref()
            .filter(|(id, _)| id == playing_id)
            .and_then(|(_, set)| {
                let p = self.lyric_prefs.choose(playing_id, set)?;
                let l = set.get(p)?;
                if l.sync == crate::lyrics::Sync::None {
                    return None;
                }
                l.lines
                    .iter()
                    .rev()
                    .find(|line| !line.instrumental && !line.text.trim().is_empty())
                    .and_then(|line| {
                        let e = if line.dur > 0 { line.end() } else { line.start.saturating_add(3200) };
                        (e > 0).then_some(e as u64)
                    })
            });
        self.audio.set_outro_lyric_end(self.generation, end_ms);
    }

    /// Push a SponsorBlock non-music outro start timestamp (ms) to the audio engine so Automix
    /// dissolves cleanly BEFORE hitting an MV outro skit/credits instead of cutting abruptly.
    pub(super) fn sync_outro_sb_end(&self) {
        if !self.sponsorblock {
            self.audio.set_outro_sb_end(self.generation, None);
            return;
        }
        let Some(playing_id) = self.playing_id() else {
            self.audio.set_outro_sb_end(self.generation, None);
            return;
        };
        let duration = self
            .audio
            .status
            .duration()
            .map(|d| d.as_secs_f64())
            .or_else(|| self.playing_track().and_then(|t| t.duration).map(f64::from));
        let end_ms = duration.and_then(|dur| {
            let segs = self
                .segments
                .as_ref()
                .filter(|(id, _)| id == playing_id)
                .map(|(_, s)| s)
                .or_else(|| self.segments_cache.get(playing_id))?;
            segs.iter()
                .filter(|s| s.fits(dur) && s.end >= dur - 1.5 && s.start > 15.0)
                .map(|s| (s.start * 1000.0).round() as u64)
                .min()
        });
        self.audio.set_outro_sb_end(self.generation, end_ms);
    }

    /// Push Muziz Sing vocal separator settings to the audio engine (click-free 30 ms glide)
    /// and trigger studio AI MDX-Net vocal stem separation for the playing track when enabled.
    pub(super) fn sync_sing(&mut self) {
        let mut effective = self.sing;
        if self.stereo.mono {
            effective.enabled = false;
        }
        self.audio.set_sing(effective);
        if effective.enabled {
            self.ensure_ai_sing_stem();
        } else if !self.spatial.enabled || self.stereo.mono {
            self.ai_sing_asked = None;
            self.ai_sing_status = None;
            self.audio.set_sing_stem(0, None);
        }
    }

    /// Request local CoreML/ONNX MDX-Net vocal/instrumental separation for the playing track
    /// when either Muziz Sing OR Spatial Audio (AI Object 3D) is enabled (deduplicated per
    /// `(generation, video_id)` so Sing & Spatial share one single separation pass + disk cache).
    pub(super) fn ensure_ai_sing_stem(&mut self) {
        if (!self.sing.enabled && !self.spatial.enabled) || self.stereo.mono {
            return;
        }
        let Some(video_id) = self.playing_id().map(str::to_owned) else { return };
        let generation = self.generation;
        if self.ai_sing_asked.as_ref().is_some_and(|(g, id)| *g == generation && id == &video_id) {
            return;
        }
        self.ai_sing_asked = Some((generation, video_id.clone()));
        self.ai_sing_status = Some((generation, "Đang khởi động AI tách giọng…".to_owned(), false));
        let playhead_secs = self.current_at().as_secs_f64();
        self.backend.request(Req::SeparateVocalsAi {
            video_id,
            generation,
            playhead_secs,
        });
    }

    /// Quick-toggle Muziz Sing (Karaoke vocal attenuation) on/off.
    pub(super) fn toggle_sing(&mut self) {
        self.sing.enabled = !self.sing.enabled;
        if self.sing.enabled {
            if self.sing.vocal_level >= 0.98 {
                self.sing.vocal_level = crate::audio::sing::DEFAULT_VOCAL_LEVEL;
            }
            if self.stereo.mono {
                self.stereo.mono = false;
                self.audio.set_stereo(self.stereo);
            }
        }
        self.sync_sing();
    }

    /// Toggle Spatial Audio on/off from player controls or command palette.
    pub(super) fn toggle_spatial(&mut self) {
        self.spatial.enabled = !self.spatial.enabled;
        if self.spatial.enabled && self.stereo.mono {
            self.stereo.mono = false;
            self.audio.set_stereo(self.stereo);
        }
        self.sync_spatial();
    }

    pub(crate) fn set_crossfade(&mut self) {
        if self.crossfade {
            self.clear_staged();
        }
        self.audio.set_crossfade(if self.crossfade { self.crossfade_secs } else { 0 });
    }

    pub(crate) fn set_gapless(&mut self) {
        if !self.gapless {
            self.clear_staged();
        }
        self.audio.set_gapless(self.gapless);
    }

    fn alloc_generation(&mut self) -> u64 {
        self.gen_counter += 1;
        self.gen_counter
    }

    /// What track gapless handoff should stage after the current song. Returns `None` at
    /// the end of a playlist still loading (`queue.fill.is_some()`), where `Queue::advance`
    /// waits for more tracks instead of wrapping on Repeat All.
    fn gapless_next(&self, repeat_one: bool) -> Option<&Track> {
        let track = if repeat_one {
            self.current()
        } else if self.queue.fill.is_some() && self.queue.at_end() {
            None
        } else {
            self.queue.upcoming()
        }?;
        (!(self.hide_explicit && track.explicit)).then_some(track)
    }

    /// Stage the next track's decoder ahead of the current song's end for gapless handoff.
    pub(super) fn stage_next(&mut self, after: u64) {
        if after != self.generation || !self.gapless || self.crossfade || !self.audio.status.started(after) {
            return;
        }
        // A-B repeat goes back before the end: no next song to fetch on every pass.
        if self.ab_stretch().is_some() {
            return;
        }
        let repeat_one = self.repeats_one();
        let Some(track) = self.gapless_next(repeat_one).cloned() else { return };
        let song_of = self.song_of(&track);
        let generation = self.alloc_generation();
        let fallback_duration_ms = track.duration.map_or(0, |d| d as u64 * 1000);
        self.audio.status.staged_gen.store(generation, Ordering::Release);
        self.staged = Some(StagedNext { after, generation, repeat_one, want_song: song_of.is_some(), track: track.clone(), song: None });
        self.backend.request(Req::StageNext { video_id: track.id, after, generation, song_of, fallback_duration_ms });
    }

    /// Drop any staged gapless next track (when the queue, repeat/shuffle, or settings change).
    pub(super) fn clear_staged(&mut self) {
        if self.staged.take().is_some() {
            self.audio.status.staged_gen.store(0, Ordering::Release);
            self.audio.send(AudioCmd::ClearNext);
        }
    }

    /// Every frame: if what plays next no longer matches the staged gapless track, drop it so
    /// the audio engine won't play the wrong one.
    pub(super) fn sync_staged(&mut self) {
        let Some(staged) = &self.staged else { return };
        let repeat_one = self.repeats_one();
        let expected = self.gapless_next(repeat_one);
        let matches = self.gapless
            && !self.crossfade
            && staged.after == self.generation
            && staged.repeat_one == repeat_one
            && expected.is_some_and(|t| t.id == staged.track.id && self.wants_song_version(t) == staged.want_song);
        if !matches {
            self.clear_staged();
        }
    }

    /// Stop an already-started gapless track that has no queue slot to advance into.
    fn stop_untracked_gapless(&mut self) {
        self.generation = self.alloc_generation();
        self.audio.status.wanted_gen.store(self.generation, Ordering::Relaxed);
        self.audio.send(AudioCmd::Stop);
        self.ended = self.queue.at_end();
        if self.ended {
            self.top_up();
        }
    }

    /// The staged gapless track `generation` began playing seamlessly after the previous song:
    /// advance the queue and refresh UI/media/lyrics without touching the audio player.
    pub(super) fn on_gapless_advanced(&mut self, generation: u64) {
        let stay_video = self.video_picked() || self.pending_auto_video.is_some();
        self.sync_staged();
        let Some(staged) = self.staged.take().filter(|s| s.generation == generation) else {
            // `clear_staged` raced with the audio thread's gate: the engine already switched
            // to `generation` by itself (`wanted_gen == generation`). Catch up as if the
            // previous song had finished so UI and engine stay on the same generation.
            if self.audio.status.wanted_gen.load(Ordering::Relaxed) == generation {
                self.left_at_end();
                let before = self.generation;
                self.auto_advance(self.repeats_one());
                if self.generation == before {
                    self.stop_untracked_gapless();
                }
            }
            return;
        };
        if !staged.repeat_one && !self.queue.advance() {
            self.stop_untracked_gapless();
            return;
        }
        self.queue.started();
        self.queue.expect_playback(generation);
        self.queue.confirm_playback(generation);
        self.left_at_end();
        self.left_from = self.current().map(|t| t.id.clone());
        self.generation = generation;
        // Default priority stays on Music unless auto-advancing from the Video tab.
        self.video_choice = None;
        self.pending_auto_video = None;
        self.recoveries = 0;
        self.skip_streak = 0;
        self.resume_at = None;
        self.resume_counts = false;
        self.ended = false;
        self.buffering = false;
        self.seek_drag = None;
        let track = self.current().cloned().unwrap_or(staged.track);
        // Gapless is on by default: most songs of a playlist played through start here.
        self.note_list_place(&track.id);
        let shown = match staged.song {
            Some(song) => {
                let song = Track { album: song.album.or(track.album.clone()), thumbs: if song.thumbs.is_empty() { track.thumbs.clone() } else { song.thumbs }, ..song };
                self.playing_as = Some(PlayingAs { generation, listed: track.id.clone(), song: song.clone() });
                song
            }
            None => {
                self.playing_as = None;
                track
            }
        };
        if stay_video {
            self.carry_video_tab_if_available();
        }
        self.backend.request(Req::GaplessStarted { video_id: shown.id.clone(), generation });
        self.show_in_media(&shown);
        if let Some(m) = &mut self.media {
            m.start(Duration::ZERO);
        }
        self.request_art();
        self.refresh_lyrics(shown);
        self.sync_outro_lyric_end();
        self.sync_outro_sb_end();
        self.top_up();
        self.prefetch_next();
    }

    /// `t` is explicit while those are hidden: it won't play, and the toast says why.
    pub(super) fn explicit_hidden(&mut self, t: &Track) -> bool {
        let hidden = self.hide_explicit && t.explicit;
        if hidden {
            self.toast(crate::tr!("status-explicit-skipped"));
        }
        hidden
    }

    /// Repeat One replays the song, unless it's an explicit one left to finish when those
    /// were hidden.
    pub(super) fn repeats_one(&self) -> bool {
        self.queue.repeat == Repeat::One && !self.current().is_some_and(|t| self.hide_explicit && t.explicit)
    }

    /// Applies Settings › Playback › Find speakers on your network: on, speakers are looked
    /// for; off, they're forgotten, and ones playing hand the music back to Windows' default
    /// device.
    pub(super) fn set_local_network(&mut self) {
        use crate::destination::{self, Destination};
        destination::set_allowed(self.local_network);
        if self.local_network {
            destination::discover();
        } else if self.destination.is_remote() {
            self.destination = Destination::default();
            self.destination_name.clear();
            self.audio.send(crate::audio::AudioCmd::SetDestination(Destination::default()));
        }
    }

    /// Explicit songs hidden or shown again: queued ones go (all but the one playing; a
    /// jam guest's queue is the host's), and YouTube's Restricted Mode applies to what
    /// loads from now on.
    /// Settings › Playback › Show podcasts: Home and the library are asked for again, with
    /// or without them.
    #[allow(dead_code)]
    pub(super) fn set_show_podcasts(&mut self) {
        crate::ytm::set_podcasts(self.show_podcasts);
        if !self.show_podcasts && self.page == super::Page::Library(super::LibTab::Podcasts) {
            self.page = super::Page::Library(super::LibTab::Playlists);
        }
        self.search = None;
        self.home_mood = false;
        self.request_home(None);
        if self.logged_in {
            self.backend.request(Req::Library);
        }
    }

    /// Settings › Song info: what's on screen is asked for again in the new language.
    pub(super) fn set_locale(&mut self) {
        self.backend.set_locale(self.locale);
        self.search = None;
        self.scoped.clear();
        self.mood = None;
        self.lists.outdate();
        self.home_mood = false;
        self.request_home(None);
        if self.logged_in {
            self.backend.request(Req::Library);
        }
    }

    pub(super) fn set_hide_explicit(&mut self) {
        self.queue.hide_explicit = self.hide_explicit;
        self.find.hide_explicit = self.hide_explicit;
        self.queue.drop_explicit();
        // What was fetched ahead may have gone.
        self.prefetch_next();
        self.backend.set_hide_explicit(self.hide_explicit, self.restricted_mode);
    }

    /// Ask SponsorBlock about the playing song when auto-skip is enabled OR when playing a
    /// music video (so studio-timed lyrics auto-sync past non-music intros/skits even if skip is off).
    pub(super) fn request_segments(&mut self) {
        if self.segments.is_some() {
            return;
        }
        let want = self.sponsorblock || self.playing_track().is_some_and(Track::is_video_stream);
        if !want {
            return;
        }
        // What plays: a song version's segments are its own.
        let Some(video_id) = self.playing_id().map(str::to_owned) else { return };
        if let Some(cached) = self.segments_cache.get(&video_id).cloned() {
            self.segments = Some((video_id, cached));
            self.sync_outro_sb_end();
            return;
        }
        self.backend.request(Req::Segments { video_id });
    }

    /// Non-music MV intro/intermission breaks that should be subtracted from the playback
    /// clock when displaying studio-timed `lyrics` over a music video.
    pub(super) fn mv_lyric_breaks(&self, id: &str, lyrics: &crate::lyrics::Lyrics) -> Vec<(f64, f64)> {
        if lyrics.provider.is_video_native() {
            return Vec::new();
        }
        let Some((seg_id, segs)) = &self.segments else { return Vec::new() };
        if seg_id != id || segs.is_empty() {
            return Vec::new();
        }
        let Some(dur) = self
            .audio
            .status
            .duration()
            .map(|d| d.as_secs_f64())
            .or_else(|| self.playing_track().and_then(|t| t.duration).map(f64::from))
        else {
            return Vec::new();
        };
        if crate::sponsorblock::lyrics_need_mv_offset(lyrics, segs, dur) {
            crate::sponsorblock::non_music_breaks(segs, dur)
        } else {
            Vec::new()
        }
    }

    /// Kick off local Metal Whisper AI alignment (`ggml-base-q5_1.bin`) for an unsynced track.
    pub(super) fn trigger_ai_align(&mut self, video_id: String, plain: crate::lyrics::Lyrics) {
        if self.ai_align_status.as_ref().is_some_and(|(id, _)| id == &video_id) {
            return;
        }
        let duration_ms = self
            .audio
            .status
            .duration()
            .map(|d| d.as_millis() as i32)
            .filter(|&ms| ms > 10_000)
            .or_else(|| self.current().and_then(|t| t.duration).map(|s| s as i32 * 1000))
            .unwrap_or(0);
        self.ai_align_status = Some((video_id.clone(), "Đang khởi động Whisper AI…".to_owned()));
        self.backend.request(Req::AlignLyricsAi { video_id, plain, duration_ms });
    }

    /// Automatic audio cross-correlation MV offset (`(mv_time - studio_time_secs, confidence)`)
    /// applied when the active lyrics are studio-timed on a YouTube video.
    pub(super) fn mv_auto_offset_for(&self, id: &str, lyrics: &crate::lyrics::Lyrics) -> Option<(f64, f32)> {
        if lyrics.provider.is_video_native() || lyrics.sync == crate::lyrics::Sync::None {
            return None;
        }
        self.mv_auto_offset
            .as_ref()
            .filter(|(vid, _, _)| vid == id)
            .map(|(_, s, conf)| (*s, *conf))
    }

    /// Audible playback position mapped onto the studio lyrics timeline (removing output
    /// buffer latency and any cross-correlated MV intro offset or SponsorBlock non-music breaks).
    pub(super) fn lyric_pos_raw(&self, id: &str, lyrics: &crate::lyrics::Lyrics) -> f64 {
        let audible = (self.audio.status.position_smooth().as_secs_f64() - self.audio.status.lyric_latency().as_secs_f64()).max(0.0);
        if lyrics.provider.is_video_native() {
            return audible;
        }
        let breaks = self.mv_lyric_breaks(id, lyrics);
        if let Some((auto_off, conf)) = self.mv_auto_offset_for(id, lyrics)
            && conf >= crate::audio::sync::VERIFIED_CONFIDENCE
        {
            // Verified acoustic cross-correlation is exact to ~10 ms for the intro; layer any
            // mid-song SponsorBlock skits (`start > 15s`) on top when present.
            let mid_breaks: Vec<(f64, f64)> = breaks.into_iter().filter(|(s, _)| *s > 15.0).collect();
            let after_mid = if mid_breaks.is_empty() { audible } else { crate::sponsorblock::video_to_studio_time(audible, &mid_breaks) };
            return (after_mid - auto_off).max(0.0);
        }
        if !breaks.is_empty() {
            return crate::sponsorblock::video_to_studio_time(audible, &breaks);
        }
        if let Some((auto_off, _)) = self.mv_auto_offset_for(id, lyrics)
            && auto_off.abs() > 0.05
        {
            (audible - auto_off).max(0.0)
        } else {
            audible
        }
    }

    /// Inverse of [`Self::lyric_pos_raw`] + user offset: map a clicked lyric timestamp back to
    /// the audio player's clock so seeking lands on the exact vocal line even in MVs with intros.
    pub(super) fn lyric_seek_target(&self, id: &str, lyrics: &crate::lyrics::Lyrics, studio_s: f64) -> f64 {
        let with_offset = studio_s + self.lyric_prefs.offset(id, lyrics.provider, lyrics.sync == crate::lyrics::Sync::Word);
        let on_video = if lyrics.provider.is_video_native() {
            with_offset
        } else {
            let breaks = self.mv_lyric_breaks(id, lyrics);
            if let Some((auto_off, conf)) = self.mv_auto_offset_for(id, lyrics)
                && conf >= crate::audio::sync::VERIFIED_CONFIDENCE
            {
                let mid_breaks: Vec<(f64, f64)> = breaks.into_iter().filter(|(s, _)| *s > 15.0).collect();
                let shifted = (with_offset + auto_off).max(0.0);
                if mid_breaks.is_empty() { shifted } else { crate::sponsorblock::studio_to_video_time(shifted, &mid_breaks) }
            } else if !breaks.is_empty() {
                crate::sponsorblock::studio_to_video_time(with_offset, &breaks)
            } else {
                let off = self.mv_auto_offset_for(id, lyrics).map_or(0.0, |(s, _)| s);
                (with_offset + off).max(0.0)
            }
        };
        (on_video + self.audio.status.lyric_latency().as_secs_f64()).max(0.0)
    }

    /// Jump over a SponsorBlock segment once playback is inside it; one that runs to the
    /// end finishes the song. A guest in a jam follows the host, who does the skipping.
    pub(super) fn skip_segments(&mut self, ctx: &egui::Context, now: f64) {
        if !self.sponsorblock || self.resume_at.is_some() || self.buffering || !self.playing() {
            return;
        }
        let Some((id, segs)) = &self.segments else { return };
        // A seek takes a moment to show in the position: don't send it twice.
        if self.playing_id() != Some(id.as_str()) || now - self.segment_skipped < 1.5 {
            return;
        }
        // The stream's own length: the song row's can be another cut's (the song's,
        // where the video plays), and a segment marked on another cut skips wrong.
        let Some(duration) = self.audio.status.duration().map(|d| d.as_secs_f64()) else { return };
        let pos = self.audio.status.position().as_secs_f64();
        // Not one an A-B loop starts in: picked to be heard, and skipped it'd only go back there.
        let from = self.ab_stretch().map(|(start, _)| start);
        let mut segs = segs.iter().filter(|s| s.fits(duration) && !from.is_some_and(|a| a >= s.start && a < s.end));
        let Some(seg) = segs.clone().find(|s| pos >= s.start && pos < s.end - 0.3).copied() else {
            // Wake up for the next one even when nothing else repaints.
            if let Some(next) = segs.find(|s| s.start > pos) {
                ctx.request_repaint_after(Duration::from_secs_f64(next.start - pos + 0.05));
            }
            return;
        };
        self.segment_skipped = now;
        log::info!("sponsorblock: skipping {:.1}–{:.1} s", seg.start, seg.end);
        if seg.start < 20.0 {
            self.mv_intro_skipped = Some("Đã bỏ qua intro MV".to_owned());
        }
        match self.ab_stretch() {
            // With A-B repeat, a skip to its end or past goes back to its start, as reaching
            // the end would; any other stays in the song, which doesn't finish while it loops.
            Some((start, end)) if pos >= end || seg.end >= end => self.loop_back(start),
            None if seg.end >= duration - 1.0 => {
                self.handoff = true;
                self.auto_advance(self.repeats_one());
                self.handoff = false;
            }
            _ => self.audio.send(AudioCmd::Seek(Duration::from_secs_f64(seg.end))),
        }
    }

    /// Fetch whatever plays after the current track so skipping is instant.
    pub(super) fn prefetch_next(&mut self) {
        if let Some(t) = self.queue.upcoming().cloned() {
            if self.staged.as_ref().is_none_or(|s| s.track.id != t.id) {
                self.backend.request(Req::Prefetch { video_id: t.id.clone(), song_of: self.song_of(&t) });
            }
            // Warm upcoming track's lyrics in the background so Next / auto-advance shows lyrics in 0 ms.
            self.backend.request(Req::PrefetchLyrics(t.clone()));
            // Warm upcoming track's SponsorBlock segments so MV intros skip BEFORE Automix starts.
            if self.sponsorblock && !crate::model::is_external_id(&t.id) && !self.segments_cache.contains_key(&t.id) {
                self.backend.request(Req::Segments { video_id: t.id });
            }
        }
        self.prefetch_upcoming_music_video();
    }

    pub(super) fn next(&mut self) {
        let keep_full_video = should_keep_video_on_manual_skip(self.fullscreen, self.video_full);
        if !self.queue.advance() {
            return;
        }
        self.mascot.on_skip();
        self.cover_flip.dir_hint = 1.0;
        self.play_current();
        if keep_full_video {
            self.carry_video_tab_if_available();
        }
    }

    pub(super) fn skip_disliked(&mut self) {
        let generation = self.generation;
        // With just this track in the queue, Repeat all would play it again.
        if self.queue.repeat != Repeat::All || self.queue.entries.len() > 1 || self.queue.fill.is_some() {
            self.next();
        }
        if self.generation == generation {
            // Nothing to advance to yet. Cancel a buffered play too, and carry on
            // if more of the playlist or an autoplay queue arrives.
            self.note_where_left();
            self.left_from = None;
            self.clear_staged();
            self.generation = self.alloc_generation();
            self.audio.status.wanted_gen.store(self.generation, Ordering::Relaxed);
            self.audio.send(AudioCmd::Stop);
            self.buffering = false;
            self.seek_drag = None;
            self.resume_at = Some(Duration::ZERO);
            self.resume_counts = true;
            self.ended = true;
            self.top_up();
        }
    }

    pub(super) fn prev(&mut self) {
        let keep_full_video = should_keep_video_on_manual_skip(self.fullscreen, self.video_full);
        // Always step directly to the previous track instead of restarting the current song.
        if self.queue.back() {
            self.mascot.on_skip();
            self.cover_flip.dir_hint = -1.0;
            self.play_current();
            if keep_full_video {
                self.carry_video_tab_if_available();
            }
        }
    }

    pub(super) fn seek_to(&mut self, at: Duration) {
        self.seek_wheel_seeked(at.as_secs_f32());
        if let Some((_, Some(player))) = &self.video {
            player.note_seek();
        }
        if self.resume_at.is_some() {
            // Restored but not loaded yet (nothing for the player to seek): move the start point instead.
            self.resume_at = Some(at);
            self.audio.status.position_ms.store(at.as_millis() as u64, Ordering::Relaxed);
        } else {
            self.audio.send(AudioCmd::Seek(at));
        }
    }

    pub(super) fn toggle(&mut self) {
        self.offline_play_pending = None;
        if self.queue.index.is_none() {
            return;
        }
        if let Some(at) = self.resume_at {
            // Last session's song, already counted when it started then (unless it was
            // another device's).
            let report = std::mem::take(&mut self.resume_counts);
            self.play_current_at(at, report);
            return;
        }
        let playing = self.playing();
        if playing {
            // Flip playing state immediately on the UI thread so video frames freeze on the
            // exact click frame without waiting for the audio thread to dequeue Pause.
            self.audio.status.playing.store(false, Ordering::Relaxed);
        }
        // The media controls catch up in `logic` once the player has switched.
        self.audio.send(if playing { AudioCmd::Pause } else { AudioCmd::Resume });
    }

    /// The Shuffle button: on, or off putting the queue back in order (see `Queue::toggle_shuffle`).
    pub(super) fn toggle_shuffle(&mut self) {
        let unplayed_only = self.shuffle_unplayed_albums && matches!(&self.queue_source, Some(crate::model::Target::Album(_)));
        self.queue.toggle_shuffle_with_history(unplayed_only);
        self.smart_mix();
        // Waiting at the end for a playlist's next page, with songs after this one now.
        if !self.queue.at_end() && self.queue.fill.as_mut().is_some_and(|f| std::mem::take(&mut f.ran_out)) {
            return self.next();
        }
        // Off can leave the song playing last, so autoplay's songs are wanted now.
        self.top_up();
        self.prefetch_next();
    }
}

/// `at` moved by `ms`, not before the start.
fn shifted(at: Duration, ms: i64) -> Duration {
    Duration::from_millis((at.as_millis() as i64).saturating_add(ms).max(0) as u64)
}

#[cfg(test)]
mod tests {
    use super::{as_song_version, has_song_version, has_stand_in, shows_video_switch, video_on};

    /// "Songs only", as Now playing works it out: songs, not videos, with no liked video
    /// behind.
    fn songs_only(play_songs: bool, setting: bool, stands_for: bool) -> bool {
        play_songs && !setting && !stands_for
    }

    #[test]
    fn the_switch_choice_is_apart_from_the_setting() {
        // Show music videos on, Song picked on a music video: the video still plays as its
        // song, but the setting stays on and the switch stays to pick Video again (#675).
        assert!(!video_on(true, Some(false)));
        assert!(as_song_version(true, true, Some(false), true));
        // A plain upload has no song version to switch to.
        assert!(!as_song_version(true, true, Some(false), false));
        assert!(shows_video_switch(false, true, true, false));
        // A song whose paired official music video exists keeps the switch visible.
        assert!(shows_video_switch(false, false, false, true));

        // Show music videos off, Video picked for this play: it plays its video, and a new
        // play goes back to its song.
        assert!(video_on(false, Some(true)));
        assert!(!as_song_version(true, false, Some(true), true));
        assert!(shows_video_switch(songs_only(true, false, false), true, false, false));
    }

    #[test]
    fn song_on_a_video_with_no_song_version_hides_the_video() {
        // A plain video upload or a music video with "Songs not videos" off has nothing to
        // swap to: Song only records the choice (the setting stays on), the video is hidden
        // and the switch shows Song.
        for (play_songs, music_video) in [(true, false), (false, true)] {
            assert!(!has_song_version(play_songs, music_video));
            assert!(!video_on(true, Some(false)));
            assert!(!as_song_version(play_songs, true, Some(false), music_video));
        }
        // A music video with a song version does swap.
        assert!(has_song_version(true, true));
        // Video again shows it.
        assert!(video_on(true, Some(true)));
    }

    #[test]
    fn without_a_choice_a_new_play_follows_the_setting() {
        assert!(video_on(true, None));
        assert!(!as_song_version(true, true, None, true));
        assert!(!video_on(false, None));
        assert!(as_song_version(true, false, None, true));
        // Off: an ordinary song keeps no switch, but a music video keeps its own, and a
        // song standing in for a liked video is that video's too.
        assert!(!shows_video_switch(songs_only(true, false, false), false, false, true));
        assert!(shows_video_switch(songs_only(true, false, false), true, false, false));
        assert!(shows_video_switch(songs_only(true, false, true), false, false, true));
        // A stand-in that actually has a video shows the switch; an audio-only stand-in
        // (e.g. Apple Music / Spotify / Zing resolved to audio-only YTM with no MV) hides it.
        assert!(shows_video_switch(songs_only(true, false, false), false, true, false));
        assert!(!shows_video_switch(false, false, false, false));
        // "Songs not videos" off: no song version, though the switch can still show.
        assert!(!as_song_version(false, false, Some(false), true));
    }

    #[test]
    fn a_video_whose_song_is_on_show_has_a_listed_upload_to_return_to() {
        // Choosing Video again right after Song must restart the video, not early-return
        // because `playing_as` hasn't been set by the response yet (#675).
        assert!(has_stand_in(false, true));
        assert!(has_stand_in(true, false));
        // Already playing the listed upload: nothing to restart.
        assert!(!has_stand_in(false, false));
    }

    #[test]
    fn manual_track_switches_crossfade_consistently_with_next() {
        assert!(super::should_handoff(true, false, false, true));
        assert!(super::should_handoff(false, true, false, true));
        assert!(!super::should_handoff(false, false, false, true));
        // Same-track audio/video swaps and stream recovery never overlap with themselves.
        assert!(!super::should_handoff(false, true, true, false));
        assert!(!super::should_handoff(false, true, false, false));
        assert!(!super::should_handoff(true, true, true, true));
    }

    #[test]
    fn switching_song_and_video_tabs_keeps_audio_choice_and_clock_offset() {
        assert!(!video_on(false, Some(false)));
        assert!(video_on(false, Some(true)));
        assert!(!video_on(true, Some(false)));
        assert!(video_on(true, Some(true)));
    }

    #[test]
    fn default_tab_is_always_song_even_for_music_video() {
        assert!(!super::tab_video_picked(None));
        assert!(!super::tab_video_picked(Some(false)));
        assert!(super::tab_video_picked(Some(true)));
    }

    #[test]
    fn auto_advance_from_video_stays_on_video_unless_next_has_no_video() {
        use super::{AutoVideoDisposition, auto_video_disposition, should_keep_video_on_manual_skip};
        assert_eq!(auto_video_disposition(true, false, false), AutoVideoDisposition::StayVideo);
        assert_eq!(auto_video_disposition(false, true, false), AutoVideoDisposition::StayVideo);
        assert_eq!(auto_video_disposition(false, false, true), AutoVideoDisposition::AwaitLookup);
        assert_eq!(auto_video_disposition(false, false, false), AutoVideoDisposition::FallbackMusic);
        assert!(should_keep_video_on_manual_skip(true, true));
        assert!(!should_keep_video_on_manual_skip(false, false));
        assert!(!should_keep_video_on_manual_skip(true, false));
    }
}

fn should_keep_video_on_manual_skip(fullscreen: bool, video_full: bool) -> bool {
    fullscreen && video_full
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutoVideoDisposition {
    StayVideo,
    AwaitLookup,
    FallbackMusic,
}

fn auto_video_disposition(has_direct_video: bool, has_paired_video: bool, lookup_pending: bool) -> AutoVideoDisposition {
    if has_direct_video || has_paired_video {
        AutoVideoDisposition::StayVideo
    } else if lookup_pending {
        AutoVideoDisposition::AwaitLookup
    } else {
        AutoVideoDisposition::FallbackMusic
    }
}

/// True when transitioning to the next track should overlap via `AudioCmd::Handoff`
/// instead of hard-cutting.
fn should_handoff(handoff: bool, crossfade_skips: bool, swap: bool, report: bool) -> bool {
    !swap && report && (handoff || crossfade_skips)
}
