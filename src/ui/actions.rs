//! What clicks and keys ask for: the actions pages queue up, and keyboard shortcuts.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::backend::{LinkUse, Req, UnlikeVersions};
use crate::link::Link;
use crate::model::{Target, Track};

use super::lists::{self, LIBRARY_SONGS, LIKED_MUSIC};
use super::queue::{QueueFill, QueueList};
use super::undo::Undo;
use super::{Action, App, Dialog, LibTab, NpTab, Page, SongCredits, Unlike, palette, transfer};

/// Visual state of one active or recently completed MP3/MP4 export card in the Download Progress HUD.
pub(super) enum ExportState {
    Running,
    Done {
        path: std::path::PathBuf,
        effects: Vec<String>,
        finished_at: f64,
    },
    Failed {
        finished_at: f64,
    },
}

/// One item shown in the floating Download Progress (%) HUD.
pub(super) struct ExportTask {
    pub id: u64,
    pub title: String,
    pub format: String,
    pub pct: u8,
    pub stage: String,
    pub state: ExportState,
    pub started_at: f64,
}

/// Native system file/folder dialog result handed back from the picker thread to `App`.
pub(super) enum PickedDownload {
    Single {
        track: Track,
        for_video: Option<String>,
        save_path: std::path::PathBuf,
        as_video: bool,
        video_id_override: Option<String>,
        video_quality: u32,
        clock_offset_ms: i64,
    },
    Many {
        target: Option<Target>,
        title: String,
        tracks: Option<Vec<Track>>,
        dest_dir: std::path::PathBuf,
    },
}

impl App {
    /// Drain a completed native Save/Folder dialog choice and dispatch the processed download.
    pub(super) fn download_picked(&mut self, now: f64) {
        let Some(picked) = self.picked_download.lock().unwrap().take() else { return };
        match picked {
            PickedDownload::Single {
                track,
                for_video,
                save_path,
                as_video,
                video_id_override,
                video_quality,
                clock_offset_ms,
            } => {
                if let Some(parent) = save_path.parent() {
                    crate::downloads::set_folder(parent.to_path_buf());
                }
                // Force-sync every UI audio toggle into `AudioStatus` before capturing the immutable
                // export snapshot so Hi-Res, Spatial Audio, Muziz Sing, EQ, and Reverb always match 1:1.
                self.set_eq();
                self.audio.set_stereo(self.stereo);
                self.sync_ai_sound();
                self.sync_spatial();
                self.sync_sing();
                let effects = crate::audio::export::ExportEffects::capture(&self.audio.status);
                let fx_list = effects.summary();
                let fmt = if as_video { "MP4".to_owned() } else { "MP3".to_owned() };
                let download_id = self.next_export_id;
                self.next_export_id = self.next_export_id.wrapping_add(1).max(1);

                let stage = if fx_list.is_empty() {
                    "Đang khởi động tải xuống…".to_owned()
                } else {
                    format!("Sẽ giữ hiệu ứng: {}", fx_list.join(" + "))
                };
                self.active_exports.push(ExportTask {
                    id: download_id,
                    title: track.title.clone(),
                    format: fmt.clone(),
                    pct: 1,
                    stage,
                    state: ExportState::Running,
                    started_at: now,
                });
                if self.active_exports.len() > 4 {
                    self.active_exports.remove(0);
                }
                self.backend.request(Req::Download {
                    download_id,
                    track,
                    for_video,
                    save_path: Some(save_path),
                    as_video,
                    video_id_override,
                    video_quality,
                    clock_offset_ms,
                    effects,
                });
            }
            PickedDownload::Many { target, title, tracks, dest_dir } => {
                crate::downloads::set_folder(dest_dir);
                self.backend.request(Req::DownloadMany { target, title, tracks, confirmed: false, kept: None });
            }
        }
    }
    pub(super) fn heard_like_action(&self, like: bool) -> Option<Action> {
        Some(Action::LikeHeard { like, video_id: self.playing_id()?.to_owned(), generation: self.generation })
    }

    fn request_unlike(&mut self, unlike: Unlike) {
        if !self.logged_in {
            self.toast(crate::tr!("status-sign-in-like"));
            return;
        }
        match unlike {
            Unlike::Track(track) => {
                if let Some(id) = track.stands_for.clone() {
                    let video = Track { id, video: true, stands_for: None, ..track.clone() };
                    self.unlike_versions(track, video);
                    return;
                }
                let send = Req::Like { video_id: track.id.clone(), like: false };
                self.unlike_soon(vec![track], send);
            }
            Unlike::Versions(song, video) => self.unlike_versions(song, video),
            Unlike::Selection(tracks) => self.set_many_likes(tracks, false),
            Unlike::Rating(track) => {
                if let Some(other) = self.find_paired_counterpart(&track.id) {
                    self.unlike_versions(track, other);
                    return;
                }
                let send = Req::RemoveRating { video_id: track.id.clone(), was_disliked: false };
                self.unlike_soon(vec![track], send);
            }
        }
    }

    fn unlike_versions(&mut self, song: Track, video: Track) {
        let send = Req::UnlikeBoth { song: song.id.clone(), video: video.id.clone() };
        self.unlike_soon(vec![song, video], send);
    }

    fn set_many_likes(&mut self, tracks: Vec<Track>, like: bool) {
        if !self.logged_in {
            self.toast(crate::tr!("status-sign-in-like"));
            return;
        }
        // Liking songs whose unlike waits: those stay liked, so it doesn't go.
        if like && tracks.iter().any(|t| self.unliking_soon(&t.id)) {
            self.undo();
        }
        let tracks: Vec<Track> = tracks.into_iter().filter(|t| self.liked.contains(&t.id) != like).collect();
        if tracks.is_empty() { return; }
        let stand_ins = tracks.iter().filter(|_| !like).filter_map(|t| Some((t.id.clone(), t.stands_for.clone()?))).collect();
        let versions = UnlikeVersions { stand_ins, ..Default::default() };
        let send = Req::LikeMany { video_ids: tracks.iter().map(|t| t.id.clone()).collect(), like, versions };
        if !like {
            return self.unlike_soon(tracks, send);
        }
        self.set_liked(&tracks, true);
        if tracks.len() > 10 {
            self.toast(crate::tr!("status-liking", count = tracks.len()));
        }
        self.backend.request(send);
    }

    pub(super) fn apply(&mut self, a: Action) {
        match a {
            // Clicking the song that's already playing pauses/resumes it, not restart it —
            // unless it's clicked in another list than the queue's, which plays it again from there.
            Action::Play(tracks, i) | Action::PlayFound(tracks, i) if tracks.get(i).is_some_and(|t| self.playing_song().is(&t.id)) && self.resume_at.is_none() && !self.click_replays() => {
                self.toggle()
            }
            Action::PlayFound(tracks, i) => {
                self.queue_source = self.page_source();
                self.queue_list = self.page_queue_list();
                self.play_list(tracks, i);
            }
            Action::PlayOffline(tracks, i) => {
                self.queue_source = None;
                self.queue_list = self.page_queue_list();
                self.play_offline_list(tracks, i);
            }
            Action::Play(tracks, i) => {
                self.queue_source = self.page_source();
                self.queue_list = self.page_queue_list();
                let fill = self.page_fill(&tracks);
                self.play_list_filling(self.listed(tracks), i, fill);
            }
            Action::Shuffle(tracks) => {
                self.queue_source = self.page_source();
                self.queue_list = self.page_queue_list();
                let fill = self.page_fill(&tracks);
                self.play_shuffled(self.listed(tracks), fill);
            }
            Action::TogglePlay => self.toggle(),
            Action::TransferPick(t) => transfer::use_pick(self, t),
            // Kept already: at once. A playlist that isn't starts with its first page.
            Action::PlayCollection(Target::Album(id) | Target::Playlist(id), shuffle) if self.opened(&id).is_some() => self.play_opened(id, shuffle),
            Action::PlayCollection(target, shuffle) => {
                // Its answer plays it, and doesn't also queue it for a request of before that failed.
                self.queue_pending.retain(|(p, _)| *p != target);
                self.toast(crate::tr!("status-starting-playback"));
                self.drop_pending_play();
                self.play_pending = Some((target.clone(), shuffle));
                match target {
                    Target::Playlist(id) => self.load_list(&id, false, false),
                    target => self.backend.request(Req::PlayCollection { target }),
                }
            }
            // All of it here already: at once. Otherwise its songs are fetched in full first.
            Action::QueueCollection(Target::Album(id) | Target::Playlist(id), next) if self.opened(&id).is_some_and(|o| o.complete) => {
                let tracks = self.opened(&id).map(|o| o.c.tracks.clone()).unwrap_or_default();
                self.queue_tracks(tracks, next);
            }
            Action::QueueCollection(target, next) => {
                // One answer each: an ask whose answer never came (it failed) gives way.
                self.queue_pending.retain(|(p, _)| *p != target);
                self.queue_pending.push((target.clone(), next));
                self.backend.request(Req::PlayCollection { target });
            }
            Action::Open(Target::Song(t)) | Action::Radio(t) if self.explicit_hidden(&t) => {}
            // Autoplay off: a song clicked plays on its own, with no similar songs after it
            // (#648). Its Radio button and Start radio still put a radio in the queue's place.
            Action::Open(Target::Song(t)) if !self.autoplay => {
                if self.playing_song().is(&t.id) {
                    return;
                }
                self.queue_source = None;
                self.queue_list = None;
                // A radio still on its way was for the queue this replaces, even if its
                // song comes back.
                self.radio_pending = None;
                self.play_for_radio(t);
            }
            Action::Open(Target::Song(t)) | Action::Radio(t) => self.start_radio(t, None),
            Action::Mix(first, mix) => self.start_radio(first, Some(mix)),
            Action::Open(Target::Album(id)) => self.go(Page::Album(id)),
            // Library › Songs is a tab, not a playlist page.
            Action::Open(Target::Playlist(id)) if id == LIBRARY_SONGS => self.go(Page::Library(LibTab::Saved)),
            Action::Open(Target::Playlist(id)) => self.go(Page::Playlist(id)),
            Action::Open(Target::Artist(id)) => self.go(Page::Artist(id)),
            Action::OpenLink(link, queue) => self.open_link(link, queue),
            Action::PlayNext(t) | Action::Enqueue(t) | Action::QueueInsert { track: t, .. } if self.explicit_hidden(&t) => {}
            Action::PlayNext(t) => {
                let start = self.queue.play_next(t);
                self.toast(crate::tr!("status-playing-next"));
                if start {
                    self.play_current();
                } else {
                    self.prefetch_next();
                }
            }
            Action::Enqueue(t) => {
                let start = self.queue.enqueue(t);
                self.toast(crate::tr!("status-added-queue"));
                if start {
                    self.play_current();
                }
            }
            Action::Go(p) => self.go(p),
            Action::QueueJump(i) => {
                // Its row may be gone: the queue changed since it was clicked.
                if i >= self.queue.entries.len() {
                    return;
                }
                self.drop_pending_play();
                self.queue.index = Some(i);
                self.queue.drop_explicit();
                self.picked = true;
                self.play_current();
            }
            Action::QueueRemove(i) => {
                if let Some(saved) = self.queue.remove(i) {
                    self.toast_undo(crate::tr!("status-removed-queue"), Undo::Queue(saved));
                    self.prefetch_next();
                }
            }
            Action::QueueRemoveMany(rows) => {
                if let Some(saved) = self.queue.remove_many(&rows) {
                    self.toast_undo(crate::tr!("status-removed-queue"), Undo::Queue(saved));
                    self.prefetch_next();
                }
            }
            Action::QueueNext(i) => {
                if self.queue.move_track(i, self.queue.index.map_or(0, |c| c + 1)) {
                    self.prefetch_next();
                }
                self.toast(crate::tr!("status-playing-next"));
            }
            Action::QueueClear => {
                if let Some(saved) = self.queue.clear() {
                    self.toast_undo(crate::tr!("status-cleared-queue"), Undo::Queue(saved));
                }
            }
            Action::Undo => self.undo(),
            Action::QueueInsert { gap, track } => {
                self.queue.insert_at(gap, track);
                self.toast(crate::tr!("status-added-queue"));
                self.prefetch_next();
            }
            Action::QueueMove { from, gap, id, .. } => {
                let same_row = self.queue.entries.get(from).is_some_and(|e| e.track.id == id);
                if same_row && self.queue.move_track(from, gap) {
                    self.prefetch_next();
                }
            }
            // Settings › Music videos › Show music videos: the default for new plays, not
            // the switch's choice for this one.
            Action::ToggleVideo => {
                self.show_video = !self.show_video;
                // Its song is playing: a video only stays in time with its own audio. A
                // song's music video goes with Video off; Video on leaves a song be.
                if self.show_video == self.current().is_some_and(Track::has_video) {
                    self.play_listed_upload();
                } else if !self.show_video && self.current().is_some_and(|t| t.music_video) && self.play_songs {
                    self.play_song_version();
                }
                // Set here, it speaks for this play too; an earlier switch choice gives way.
                self.video_choice = None;
            }
            // The Song/Video switch, on a song's music video or a music video itself.
            // Keeps the continuous playing audio locked across tabs with zero stutter or volume shift.
            Action::SongVideo(video) => self.switch_song_video_tab(video),
            Action::Seek(secs) => {
                self.seek_to(Duration::from_secs_f32(secs.max(0.0)));
                self.lyric_view.resume();
                self.video_lyric_view.resume();
            }
            Action::LoopStart(_) | Action::LoopEnd(_) | Action::LoopClear => {
                match a {
                    Action::LoopStart(secs) => self.loop_start_at(secs),
                    Action::LoopEnd(secs) => self.loop_end_at(secs),
                    _ => self.ab_loop = None,
                }
                // A next song staged to follow on doesn't while it loops, and one held off
                // near the end is due once it doesn't: staged again (or not) from here.
                self.clear_staged();
                self.audio.send(crate::audio::AudioCmd::ClearNext);
            }
            Action::Like(t, false) => {
                self.backend.record_like(t.clone(), false);
                self.request_unlike(Unlike::Track(t));
            }
            Action::Like(t, true) => {
                if !self.logged_in {
                    self.toast(crate::tr!("status-sign-in-like"));
                    return;
                }
                // Liked again while its unlike waits: that unlike just doesn't go.
                if self.unliking_soon(&t.id) {
                    return self.undo();
                }
                self.backend.record_like(t.clone(), true);
                self.mascot.on_like();
                // Optimistic: update the like state and the cached Liked songs list now.
                self.set_liked(std::slice::from_ref(&t), true);
                self.backend.request(Req::Like { video_id: t.id, like: true });
            }
            // The heart of what's playing stands for both a music video and the song version
            // standing in for it: taking it away takes both likes, whichever are there.
            Action::LikeHeard { like, video_id, generation } => {
                if generation != self.generation || self.playing_id() != Some(video_id.as_str()) {
                    return;
                }
                let Some(heard) = self.playing_track().cloned() else { return };
                let video = self.playing_as().and(self.current()).cloned();
                // Liked again while its unlike waits: both come back as they were.
                if like && [Some(&heard), video.as_ref()].into_iter().flatten().any(|t| self.unliking_soon(&t.id)) {
                    return self.undo();
                }
                match video.filter(|_| !like) {
                    Some(video) => self.request_unlike(Unlike::Versions(heard, video)),
                    _ => self.apply(Action::Like(heard, like)),
                }
            }
            Action::LikeMany(tracks, false) => self.request_unlike(Unlike::Selection(tracks)),
            Action::LikeMany(tracks, true) => self.set_many_likes(tracks, true),
            Action::Dislike(t) => {
                if !self.logged_in { self.toast(crate::tr!("status-sign-in-rate")); return; }
                let id = Some(t.id.as_str());
                let skip_generation = (self.current_id() == id || self.playing_id() == id).then_some(self.generation);
                self.rating(|id| id == t.id);
                self.set_liked(std::slice::from_ref(&t), false);
                self.backend.request(Req::Dislike { video_id: t.id, skip_generation });
            }
            Action::RemoveDislike(video_id) => {
                if !self.logged_in { self.toast(crate::tr!("status-sign-in-rate")); return; }
                self.rating(|id| id == video_id);
                self.backend.request(Req::RemoveRating { video_id, was_disliked: true });
            }
            Action::RemoveLike(track) => self.request_unlike(Unlike::Rating(track)),
            Action::Share(target) => {
                self.share_pending = Some(share_url(&target, self.youtube_links));
                self.toast(crate::tr!("status-link-copied"));
            }
            Action::Pin(id, on) => {
                self.pinned.retain(|p| *p != id);
                if on {
                    self.pinned.insert(0, id);
                }
            }
            Action::HideInSidebar(id, on) => {
                self.hidden.retain(|p| *p != id);
                if on {
                    self.hidden.push(id);
                    self.toast(crate::tr!("status-hidden-from-sidebar"));
                }
            }
            Action::Download(track) => {
                let shown_vid = self.shown_video().cloned();
                let is_current = self.current().is_some_and(|c| c.id == track.id)
                    || self.playing_as().is_some_and(|s| s.id == track.id)
                    || shown_vid.as_ref().is_some_and(|v| v.id == track.id);
                let as_video = is_current && shown_vid.is_some();
                let video_id_override = as_video.then(|| shown_vid.as_ref().map(|v| v.id.clone())).flatten();
                let clock_offset_ms = if as_video { self.video_clock_offset_ms() } else { 0 };
                let video_quality = self.video_quality;
                let for_video = if !as_video && self.playing_as().is_some_and(|s| s.id == track.id && !s.has_video()) {
                    self.current_id().map(str::to_owned)
                } else {
                    None
                };
                let ext = if as_video { "mp4" } else { "mp3" };
                let default_name = crate::downloads::suggested_filename(&track, ext);
                let default_dir = crate::downloads::folder();
                let _ = std::fs::create_dir_all(&default_dir);
                let fx = crate::audio::export::active_effects_summary(&self.audio.status);
                let title = match (as_video, fx.is_empty()) {
                    (true, true) => "Lưu video MP4".to_owned(),
                    (true, false) => format!("Lưu video MP4 ({})", fx.join(" + ")),
                    (false, true) => "Lưu nhạc MP3 (320 kbps)".to_owned(),
                    (false, false) => format!("Lưu nhạc MP3 ({})", fx.join(" + ")),
                };
                let filter_label = if as_video { "MP4 Video" } else { "MP3 Audio" };
                let slot = self.picked_download.clone();
                let wake = self.backend.clone();
                std::thread::spawn(move || {
                    let dialog = rfd::FileDialog::new()
                        .set_title(&title)
                        .set_directory(&default_dir)
                        .set_file_name(&default_name)
                        .add_filter(filter_label, &[ext]);
                    if let Some(save_path) = super::picking(|| dialog.save_file()) {
                        *slot.lock().unwrap() = Some(PickedDownload::Single {
                            track,
                            for_video,
                            save_path,
                            as_video,
                            video_id_override,
                            video_quality,
                            clock_offset_ms,
                        });
                        wake.wake();
                    }
                });
            }
            Action::DownloadMany(target, title, tracks) => {
                let default_dir = crate::downloads::folder();
                let _ = std::fs::create_dir_all(&default_dir);
                let slot = self.picked_download.clone();
                let wake = self.backend.clone();
                std::thread::spawn(move || {
                    let dialog = rfd::FileDialog::new()
                        .set_title("Chọn thư mục lưu danh sách tải xuống (MP3)")
                        .set_directory(&default_dir);
                    if let Some(dest_dir) = super::picking(|| dialog.pick_folder()) {
                        *slot.lock().unwrap() = Some(PickedDownload::Many { target, title, tracks, dest_dir });
                        wake.wake();
                    }
                });
            }
            Action::DeleteDownload(t) => self.backend.request(Req::Delete { track: t }),
            Action::CancelDownload(key) => {
                // Kept downloaded, it would start again at the next launch.
                if self.wants_downloaded(&key) {
                    self.keep_downloaded(&key, false);
                }
                self.backend.cancel_downloads(&key);
            }
            Action::KeepDownloaded(id, on) => self.keep_downloaded(&id, on),
            Action::AddToPlaylist(tracks) => {
                if !self.logged_in { return self.toast(crate::tr!("status-sign-in-edit")); }
                // One song: YouTube Music says which playlists have it, to tick them.
                let ticks = match &tracks[..] {
                    [t] => {
                        self.backend.request(Req::PlaylistsWith(t.id.clone()));
                        super::dialogs::Ticks::new(super::dialogs::Membership::Asking)
                    }
                    _ => super::dialogs::Ticks::new(super::dialogs::Membership::AddOnly),
                };
                self.dialog = Some(Dialog::PickPlaylist { tracks, query: String::new(), ticks });
            }
            Action::RemoveFromPlaylist(mut rows) => {
                let Some(c) = self.current_collection().filter(|c| c.owned && !c.is_album) else { return };
                rows.sort_unstable();
                rows.dedup();
                rows.retain(|&i| c.set_ids.get(i).is_some_and(Option::is_some));
                if rows.is_empty() {
                    self.toast(crate::tr!("status-playlist-reload"));
                    return;
                }
                let playlist = c.id.clone();
                self.remove_playlist_rows(playlist, &rows);
            }
            // The row a queued song was played from; one gone meanwhile stays gone.
            Action::RemoveQueuedFromPlaylist(row) => {
                if let Some(i) = self.own_row(&row) {
                    self.remove_playlist_rows(row.playlist.clone(), &[i]);
                }
            }
            Action::PlaylistMove { from, gap, id } => {
                // A load that started during the drag would answer with the old order.
                if self.page_list().is_some_and(|p| self.lists.loading(p)) {
                    return self.toast(crate::tr!("status-playlist-loading"));
                }
                if let Some(list) = self.page_list().map(str::to_owned) {
                    self.settle_removal(&list);
                }
                let Some(c) = self.current_collection().filter(|c| c.owned && !c.is_album && c.tracks.get(from).is_some_and(|t| t.id == id)) else { return };
                let playlist_id = c.id.clone();
                match c.move_row(from, gap) {
                    Some((set_id, before)) => {
                        // Picked rows go by number.
                        self.selection.clear();
                        let move_id = self.lists.move_sent(&playlist_id);
                        self.backend.request(Req::MoveInPlaylist { playlist_id, move_id, set_id, before });
                    }
                    None => self.toast(crate::tr!("status-playlist-reload")),
                }
            }
            Action::NewPlaylist(tracks) => {
                if self.logged_in { self.dialog = Some(Dialog::NewPlaylist { title: String::new(), tracks }); }
                else { self.toast(crate::tr!("status-sign-in-create")); }
            }
            Action::SortPlaylist(id, actions) => {
                self.sorting.insert(id.clone(), super::lists::SortWait::new(actions.clone()));
                self.backend.request(Req::SortPlaylist { id, actions });
            }
            Action::EditPlaylist => {
                // Not a picture picked for an Edit playlist that was closed since: a picker
                // still open from then writes to the old slot.
                self.picked_cover = Default::default();
                if let Some(c) = self.current_collection().filter(|c| !c.is_album) {
                    self.dialog = Some(Dialog::EditPlaylist {
                        id: c.id.clone(), title: c.title.clone(), description: c.description.clone().unwrap_or_default(), privacy: None,
                        thumbs: c.thumbs.clone(), cover: None,
                    });
                }
            }
            Action::Collaborate => {
                if let Some(id) = self.current_collection().filter(|c| !c.is_album && c.owned).map(|c| c.id.clone()) {
                    self.backend.request(Req::Collaboration(id.clone()));
                    self.dialog = Some(Dialog::Collaborate { id, info: None, busy: true, confirm_off: false });
                }
            }
            Action::SongInfo(mut t) => {
                // Some home feed songs have no length until they play: then the stream's.
                if t.duration.is_none() && self.playing_id() == Some(t.id.as_str()) {
                    t.duration = self.audio.status.stream_duration(self.generation).map(|d| d.as_secs() as u32);
                }
                // Uploads have none to ask for.
                let credits = if crate::ytm::upload_entity(&t.id).is_none() {
                    self.backend.request(Req::Credits(t.clone()));
                    SongCredits::Loading
                } else {
                    SongCredits::None
                };
                self.dialog = Some(Dialog::SongInfo { track: t, credits });
            }
            Action::Description(title, text) => self.dialog = Some(Dialog::Description { title, text }),
            Action::PreviewAlbumCover(thumbs) => self.dialog = Some(Dialog::AlbumCover(super::dialogs::AlbumCover::new(thumbs))),
            Action::DeleteUpload(t) => {
                if let Some(entity) = crate::ytm::upload_entity(&t.id) {
                    self.dialog = Some(Dialog::ConfirmDeleteUpload { entity, title: t.title });
                }
            }
            Action::DeletePlaylist => {
                if let Some(c) = self.current_collection().filter(|c| !c.is_album) {
                    self.dialog = Some(Dialog::ConfirmDelete { id: c.id.clone(), title: c.title.clone() });
                }
            }
            Action::SaveToLibrary(target, save) => {
                let is_external = matches!(
                    &target,
                    Target::Album(id) | Target::Playlist(id) if crate::sources::is_external_collection_id(id)
                );
                let card = self.find_card_for_target(&target);
                if is_external {
                    if save {
                        self.mascot.on_save_library();
                        if !self.saved_external.iter().any(|c| c.target == target)
                            && let Some(c) = card.clone()
                        {
                            self.saved_external.insert(0, c);
                        }
                    } else {
                        self.saved_external.retain(|c| c.target != target);
                    }
                    self.apply_library_save_local(&target, save, card);
                    self.toast(if save {
                        crate::tr!("status-library-saved")
                    } else {
                        crate::tr!("status-library-removed")
                    });
                } else if !self.logged_in {
                    self.toast(crate::tr!("status-sign-in-save"));
                } else {
                    let save_id = match &target {
                        Target::Album(id) => self.current_collection().filter(|c| c.is_album && c.id == *id).and_then(|c| c.save_id.clone()),
                        _ => None,
                    };
                    if !self.library_saves.start(&target, save, card.clone()) {
                        return;
                    }
                    if save {
                        self.mascot.on_save_library();
                    }
                    self.apply_library_save_local(&target, save, card);
                    self.backend.request(Req::SaveToLibrary { target, save, save_id });
                }
            }
            Action::SpeedDial(target, pin) => self.backend.request(Req::SpeedDial { target, pin }),
            Action::Subscribe(on) => {
                if !self.logged_in {
                    self.toast(crate::tr!("status-sign-in-subscribe"));
                } else if let Some(a) = self.artist.as_mut().filter(|a| a.subscribed != on)
                    && let Some(channel_id) = a.channel_id.clone()
                    // One at a time, and not queued: the pill is greyed out while one runs.
                    && self.subscriptions.start(&channel_id, on)
                {
                    // Shown at once; put back if YouTube Music refuses it.
                    a.subscribed = on;
                    self.backend.request(Req::Subscribe { channel_id, on });
                }
            }
            Action::HomeChip(params) => {
                self.home_loading = true;
                if let Some(h) = &mut self.home {
                    h.shelves.clear();
                    for c in &mut h.chips {
                        c.selected = false;
                    }
                }
                self.home_mood = params.is_some();
                self.request_home(params);
            }
            Action::OpenNowPlaying(open) => {
                if self.current().is_some() {
                    self.np_open = open;
                }
            }
            Action::Mini(on) => {
                self.focus_mini_active = false;
                self.focus_mini_interacted = false;
                self.focus_mini_switch_at = None;
                if on {
                    self.pending_video_fullscreen = false;
                }
                self.mini.request(on);
            }
            Action::VideoFullscreen => {
                self.pending_video_fullscreen = true;
                if self.mini.active() {
                    self.mini.request(false);
                }
            }
        }
    }

    /// Take `rows` (each with its `setVideoId`) out of kept playlist `playlist`.
    fn remove_playlist_rows(&mut self, playlist: String, rows: &[usize]) {
        let Some(c) = self.lists.collection_mut(&playlist) else { return };
        let items: Vec<(String, String)> = rows.iter().map(|&i| (c.tracks[i].id.clone(), c.set_ids[i].clone().unwrap_or_default())).collect();
        let taken = lists::taken(c, rows);
        // Optimistic: drop the rows now. YouTube Music is told once the Undo is gone,
        // and the playlist reloads when it confirms.
        c.remove_rows(rows);
        log::debug!("list {playlist}: removing {} entries", items.len());
        self.lists.edits.remove(&playlist, &items);
        self.sync_card_count(&playlist);
        // Picks are by row number.
        if self.page_list() == Some(playlist.as_str()) {
            self.selection.clear();
        }
        self.toast_undo(crate::tr!("status-removed-playlist"), Undo::Removal { id: playlist, rows: taken });
    }

    /// What a play from this page plays from: play buttons and rows live on the page they play from.
    fn page_source(&self) -> Option<Target> {
        match &self.page {
            Page::Album(id) => Some(Target::Album(id.clone())),
            Page::Playlist(id) => Some(Target::Playlist(id.clone())),
            Page::Library(LibTab::Songs) => Some(Target::Playlist(LIKED_MUSIC.into())),
            Page::Library(LibTab::Saved) => Some(Target::Playlist(LIBRARY_SONGS.into())),
            Page::Artist(id) => Some(Target::Artist(id.clone())),
            _ => None,
        }
    }

    /// The song list this page shows, for a click on the song playing to pause it or play it
    /// again from here (see `queue::pauses_in`). `None`: not a list.
    pub(super) fn page_queue_list(&self) -> Option<QueueList> {
        match &self.page {
            Page::Library(LibTab::History) => Some(QueueList::History),
            Page::Library(LibTab::Uploads) => Some(QueueList::Uploads),
            Page::Library(LibTab::Downloads) => Some(match &self.offline_playlist {
                Some(id) => QueueList::Offline(id.clone()),
                None => QueueList::Downloads,
            }),
            _ => self.page_source().as_ref().and_then(QueueList::of),
        }
    }

    /// A click on the song playing, in this page's list, plays it again from here and the
    /// queue becomes this list, rather than pausing it: the queue plays from somewhere else.
    pub(super) fn click_replays(&self) -> bool {
        !super::queue::pauses_in(self.page_queue_list().as_ref(), self.queue_list.as_ref(), self.queue.plays_elsewhere())
    }

    /// `tracks` are all of the playlist on screen that's still coming in: the rest follows.
    fn page_fill(&self, tracks: &[Track]) -> Option<QueueFill> {
        let id = self.page_list().filter(|id| self.receiving(id))?;
        let o = self.opened(id).filter(|o| o.c.tracks.len() == tracks.len())?;
        Some(QueueFill { id: id.to_owned(), load: o.load, ran_out: false })
    }

    fn open_link(&mut self, link: Link, queue: bool) {
        let known = self.link_preview.take().filter(|(l, _)| *l == link).and_then(|(_, song)| song.ok());
        if crate::link::parse(&self.search_text).is_some() {
            self.reset_search();
        }
        // Songs for the queue each go there; otherwise the newest link is the one that's wanted.
        let queue = queue && matches!(link, Link::Song { .. });
        if !queue {
            self.link_pending = None;
        }
        match (&link, known) {
            (Link::Page(target), _) => return self.apply(Action::Open(target.clone())),
            (Link::Song { .. }, Some(t)) if queue => return self.apply(Action::Enqueue(t)),
            (Link::Song { list: None, .. }, Some(t)) => return self.play_from_link(&link, |app| app.play_linked(t)),
            (Link::Song { .. }, _) if queue => return self.backend.request(Req::Link { link, to: LinkUse::Queue }),
            (Link::Song { list, .. }, _) => {
                // A whole playlist takes a moment.
                if list.is_some() {
                    self.toast(crate::tr!("status-starting-playback"));
                }
                self.drop_pending_play();
            }
            (Link::Resolve(_), _) => {}
        }
        self.link_pending = Some(link.clone());
        self.backend.request(Req::Link { link, to: LinkUse::Open });
    }

    /// Play what `link` led to with `play`, its song starting where the link says (#597).
    pub(super) fn play_from_link(&mut self, link: &Link, play: impl FnOnce(&mut Self)) {
        if let Link::Song { id, start: Some(s), .. } = link {
            self.link_start = Some((id.clone(), Duration::from_secs((*s).into())));
            // Last session's song, not loaded yet: it starts there, not where it was left
            // (a seek once it starts would come before there's anything to seek).
            if self.resume_at.is_some() {
                self.seek_to_link_start();
            }
        }
        play(self);
        // Not started over, as it was on already: it goes there instead.
        self.seek_to_link_start();
        self.link_start = None;
    }

    fn seek_to_link_start(&mut self) {
        if let Some((id, _)) = &self.link_start
            && self.playing_song().is(id)
        {
            let (id, length) = (id.clone(), self.playing_track().and_then(|t| t.duration));
            if let Some(at) = self.link_start(&id, length) {
                self.seek_to(at);
            }
        }
    }

    /// Where song `id` starts, if a link playing it says and that's within its `length`:
    /// past its end, or with no length known, it plays from the start.
    pub(super) fn link_start(&mut self, id: &str, length: Option<u32>) -> Option<Duration> {
        let (_, at) = self.link_start.take_if(|(linked, _)| linked == id)?;
        length.is_some_and(|d| at < Duration::from_secs(d.into())).then_some(at)
    }

    /// An album's or playlist's songs after the current one (`next`), in their order, or at
    /// the end of the queue. Nothing playing, they start.
    pub(super) fn queue_tracks(&mut self, tracks: Vec<Track>, next: bool) {
        let hidden = self.hide_explicit;
        let tracks: Vec<Track> = tracks.into_iter().filter(|t| !(hidden && t.explicit)).collect();
        if tracks.is_empty() {
            return;
        }
        let start = self.queue.add_many(tracks.into_iter().map(Into::into).collect(), next);
        self.toast(if next { crate::tr!("status-playing-next") } else { crate::tr!("status-added-queue") });
        if start {
            self.play_current();
        } else if next {
            self.prefetch_next();
        }
    }

    /// The song of a link: as from its card, but one that's on and paused goes on too.
    pub(super) fn play_linked(&mut self, t: Track) {
        let hidden = self.hide_explicit && t.explicit;
        let paused = !hidden && !self.playing() && self.playing_song().is(&t.id);
        self.drop_pending_play();
        self.apply(Action::Open(Target::Song(t)));
        if paused {
            self.toggle();
        }
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        // Space or the arrows are being picked as a shortcut, not pressed.
        if self.hotkeys.capturing() {
            return;
        }
        let dialog_open = self.dialog.is_some() || !self.download_confirmations.is_empty();
        let backup_prompt_open = self.backup_prompt == super::BackupPrompt::Open && !dialog_open;
        let modal_open = dialog_open || egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer()).is_some();
        if !modal_open && !backup_prompt_open && !self.palette.is_open() && self.hotkeys.take_open_settings(ctx) {
            if self.mini.target() {
                self.mini.request(false);
            }
            if !self.settings_open || self.np_open {
                self.go(Page::Settings);
            }
            return;
        }
        palette::shortcut(self, ctx);
        let typing = ctx.egui_wants_keyboard_input();
        // In a text box, Ctrl+arrows move the cursor by words (and lines) instead; on a
        // focused button or slider they still skip and change the volume.
        let editing = ctx.text_edit_focused();
        let i = ctx.input(|i| {
            // Once per press, and not with Ctrl+F and the like, which mean something else.
            let k = |key: egui::Key| {
                !typing
                    && i.events.iter().any(|e| matches!(e, egui::Event::Key { key: which, pressed: true, repeat: false, modifiers, .. } if *which == key &&!modifiers.ctrl && !modifiers.alt && !modifiers.command))
            };
            let ctrl = |key| !editing && i.modifiers.ctrl && i.key_pressed(key);
            let shift = |key| k(key) && i.modifiers.shift;
            (
                k(egui::Key::Space),
                (!backup_prompt_open && i.pointer.button_pressed(egui::PointerButton::Extra1))
                    || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
                (!backup_prompt_open && i.pointer.button_pressed(egui::PointerButton::Extra2))
                    || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
                ctrl(egui::Key::ArrowRight) || shift(egui::Key::N),
                ctrl(egui::Key::ArrowLeft) || shift(egui::Key::P),
                k(egui::Key::L),
                k(egui::Key::Q),
                k(egui::Key::Plus),
                k(egui::Key::F) || k(egui::Key::F11),
                i.key_pressed(egui::Key::Escape),
                ctrl(egui::Key::ArrowUp),
                ctrl(egui::Key::ArrowDown),
                // Once per press: holding it doesn't flip back and forth.
                i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::M, pressed: true, repeat: false, modifiers, .. } if modifiers.ctrl)),
                // Once per press too: holding it doesn't fire a request every repeat.
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. }
                        if !editing && (*key == egui::Key::F5 || (*key == egui::Key::R && modifiers.ctrl)))
                }),
                // Quits for real, with Close to tray on too: GNOME has no tray to quit from (#143).
                i.modifiers.command && i.key_pressed(egui::Key::Q),
                // The toast's Undo. With Shift it would be redo, which there isn't.
                !editing && i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
            )
        });
        let (space, back, fwd, next, prev, lyr, queue, like, full, esc, vol_up, vol_down, mini, refresh, quit, undo) = i;
        // ← and → seek, unless something on screen has them: a focused widget moves the
        // focus with them (or its cursor, in a text box), and a menu, a dialog or the
        // palette is in front of the player.
        let covered = self.palette.is_open() || modal_open;
        if !typing && !covered {
            let seeks: Vec<(bool, bool)> = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Key { key: key @ (egui::Key::ArrowLeft | egui::Key::ArrowRight), pressed: true, repeat, modifiers, .. } if modifiers.is_none() => {
                            Some((*key == egui::Key::ArrowLeft, *repeat))
                        }
                        _ => None,
                    })
                    .collect()
            });
            for (back, repeat) in seeks {
                self.seek_by_key(ctx, back, repeat);
            }
        }
        if undo && self.undo.is_some() {
            self.actions.push(Action::Undo);
        }
        if quit {
            self.quit(ctx);
        }
        if mini {
            self.actions.push(Action::Mini(!self.mini.target()));
        }
        if self.mini.showing() && !super::mini::video_active() && lyr {
            let now = ctx.input(|i| i.time);
            let id = self.playing_id().map(str::to_owned);
            self.mini.toggle_lyrics(now, id.as_deref());
        }
        // The mini player has no pages or now playing to go to, nor does a window on
        // its way back until it's there.
        let (back, fwd, lyr, queue, full, esc, refresh) =
            if self.mini.busy() { (false, false, false, false, false, false, false) } else { (back, fwd, lyr, queue, full, esc, refresh) };
        if refresh {
            self.refresh();
        }
        if space {
            self.toggle();
        }
        if back {
            self.nav_back(ctx);
        }
        if fwd {
            self.nav_forward();
        }
        if next {
            self.next();
        }
        if prev {
            self.prev();
        }
        if lyr {
            self.toggle_lyrics();
        }
        if queue {
            self.toggle_queue();
        }
        // A key is pressed on purpose, as the palette's Like is: no hold to unlike.
        if like && let Some(action) = self.heard_like_action(!self.heard_liked()) {
            self.actions.push(action);
        }
        let _ = full;
        // A menu or dialog that's open takes this Esc for itself.
        if esc && !egui::Popup::is_any_open(ctx) && ctx.memory(|m| m.top_modal_layer()).is_none() {
            if self.row_drag.take().is_some() {
                // Just the drag.
            } else if self.chill_night {
                self.chill_night = false;
            } else if self.fullscreen {
                self.set_fullscreen(ctx, false);
            } else if self.settings_open && !self.np_open {
                // A search first, then Settings itself.
                if self.settings_query.is_empty() {
                    self.settings_open = false;
                } else {
                    self.settings_query.clear();
                }
            } else if self.queue.sel.on && self.queue_shown() {
                // Picking in the queue: its Esc, not the panel behind the picks.
                self.queue.sel.clear();
            } else {
                self.np_open = false;
            }
        }
        if vol_up || vol_down {
            self.nudge_volume(vol_up);
        }
    }

    /// Now playing on its lyrics, or, on them already, on its art (L and the lyrics button).
    /// It stays open, as for Q, so full screen stays too.
    pub(super) fn toggle_lyrics(&mut self) {
        if self.current().is_none() {
            return;
        }
        // Not on for a song without lyrics: now playing shows its artwork instead.
        if self.np_open && self.np_tab == NpTab::Lyrics && !self.no_lyrics() {
            self.np_tab = NpTab::Art;
        } else {
            (self.np_open, self.np_tab) = (true, NpTab::Lyrics);
        }
    }

    /// Open Now Playing (relying on OS/system fullscreen rather than in-app fullscreen).
    #[allow(dead_code)]
    pub(super) fn toggle_fullscreen(&mut self, _ctx: &egui::Context) {
        if self.mini.active() {
            self.pending_video_fullscreen = true;
            self.mini.request(false);
        } else {
            self.np_open = true;
        }
    }

    /// In now playing the queue is its Up next panel; elsewhere, the side panel.
    pub(super) fn queue_shown(&self) -> bool {
        if self.np_open { self.np_tab == NpTab::UpNext } else { self.queue_open }
    }

    pub(super) fn toggle_queue(&mut self) {
        if self.np_open {
            self.np_tab = if self.queue_shown() { NpTab::Art } else { NpTab::UpNext };
        } else {
            self.queue_open = !self.queue_open;
        }
    }

    pub(super) fn nudge_volume(&self, _up: bool) {
        // In-app volume is removed; system volume controls playback loudness at unity gain.
        if (self.audio.volume() - 1.0).abs() > 0.001 {
            self.audio.set_volume(1.0);
        }
    }

    fn build_morph_art(&self) -> super::mini::MorphArt {
        self.cover_colours()
            .map(|art| super::mini::MorphArt {
                bg_rgb: [art.mini_bg.deep_dark.r(), art.mini_bg.deep_dark.g(), art.mini_bg.deep_dark.b()],
                accent_rgb: [art.accent.r(), art.accent.g(), art.accent.b()],
                bg_rgba: Some((crate::art::SIZE, crate::art::SIZE, art.rgba.clone())),
                cover_rgba: Some((crate::art::SIZE, crate::art::SIZE, art.sharp_rgba.clone())),
            })
            .unwrap_or_else(|| {
                let a = self.accent_color();
                super::mini::MorphArt { bg_rgb: [18, 18, 24], accent_rgb: [a.r(), a.g(), a.b()], bg_rgba: None, cover_rgba: None }
            })
    }

    /// Into the mini player or back. When leaving macOS Fullscreen, start the single-step GPU
    /// morph overlay immediately (hiding the main window across the Space slide) so the user
    /// never sees the intermediate normal-size window shrink before landing in Mini View.
    pub(super) fn set_mini(&mut self, ctx: &egui::Context, on: bool, now: f64) {
        if on == self.mini.active() {
            return;
        }
        if !on {
            self.pending_mini_after_fs = None;
            self.mini.cancel_fs_exit_morph();
        }
        let os_fs = ctx.input(|i| i.viewport().fullscreen == Some(true));
        if on && (self.fullscreen || os_fs) {
            let video = self.shown_video().is_some();
            self.mini.set_morph_art(self.build_morph_art());
            self.mini.start_fullscreen_exit_morph(ctx, video);
            self.set_fullscreen(ctx, false);
            self.pending_mini_after_fs = Some(now);
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        if on && !self.pending_unlikes().is_empty() {
            self.toast = None;
            self.settle();
        }
        // With a video on show, the mini player is that video (picture in picture), even if
        // Now Playing was collapsed to the bottom bar while keeping video mode on.
        let video = on && self.shown_video().is_some();
        self.mini.set_morph_art(self.build_morph_art());
        self.mini.toggle(ctx, now, video);
    }

    /// Full screen with just the video, as on YouTube. Leaving it is leaving full screen.
    pub(super) fn set_video_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.set_fullscreen(ctx, on);
        self.video_full = on;
        if on {
            self.prefetch_upcoming_music_video();
        }
        super::nowplaying::wake_video_controls(ctx);
    }

    pub(super) fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        self.video_full = false;
        // A seek dragged when the view changed under it ends, and the cover player starts out shown.
        self.seek_drag = None;
        super::nowplaying::wake_cover_player(ctx);
        // Windows: in one step, without winit's unthemed-frame flash.
        if !crate::fullscreen::set(on) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
        ctx.request_repaint();
    }
}

/// Whether a link to it opens for others: an uploaded album's or artist's page opens
/// only for the account that uploaded it.
pub(super) fn shareable(target: &Target) -> bool {
    !matches!(target, Target::Album(id) | Target::Artist(id) if crate::ytm::uploaded(id))
}

fn share_url(target: &Target, plain: bool) -> String {
    let host = if plain { "www.youtube.com" } else { "music.youtube.com" };
    match target {
        Target::Song(t) => format!("https://{host}/watch?v={}", t.id),
        Target::Playlist(id) => format!("https://{host}/playlist?list={}", crate::ytm::list_id(id)),
        Target::Album(id) => {
            // An album's own page only exists on YouTube Music, but its playlist is the same
            // on youtube.com: a plain link uses it when a card or page has named it.
            let list = if plain { crate::ytm::album_playlist_id(id) } else { None };
            match list {
                Some(list) => format!("https://www.youtube.com/playlist?list={list}"),
                None => format!("https://music.youtube.com/browse/{id}"),
            }
        }
        Target::Artist(id) => format!("https://{host}/channel/{id}"),
    }
}

impl App {
    /// Locate full card metadata for `target` across the open collection, library, sidebar,
    /// and loaded pages (Home, Explore, Search, Artist, Mood) so saving from any menu or page
    /// preserves cover art and subtitle.
    pub(super) fn find_card_for_target(&mut self, target: &Target) -> Option<crate::model::Card> {
        if let Some(c) = self.library.as_ref().and_then(|l| match target {
            Target::Playlist(_) => l.playlists.iter().find(|c| c.target == *target),
            Target::Album(_) => l.albums.iter().find(|c| c.target == *target),
            _ => None,
        }) {
            return Some(c.clone());
        }
        if let Some(c) = self.saved_external.iter().find(|c| c.target == *target) {
            return Some(c.clone());
        }
        if let Some(c) = self.current_collection() {
            let matches_cur = match target {
                Target::Playlist(id) => !c.is_album && c.id == *id,
                Target::Album(id) => c.is_album && c.id == *id,
                _ => false,
            };
            if matches_cur {
                return Some(crate::model::Card {
                    title: c.title.clone(),
                    subtitle: c.byline(),
                    thumbs: c.thumbs.clone(),
                    target: target.clone(),
                    round: false,
                    wide: false,
                    album: None,
                    links: Vec::new(),
                });
            }
        }
        if let Some(c) = self.sidebar_cache.as_ref().and_then(|v| v.iter().find(|c| c.target == *target)) {
            return Some(c.clone());
        }
        let find_in_shelves = |shelves: &[crate::model::Shelf]| -> Option<crate::model::Card> {
            shelves
                .iter()
                .filter_map(|s| match &s.kind {
                    crate::model::ShelfKind::Cards(cards) => Some(cards.as_slice()),
                    _ => None,
                })
                .flatten()
                .find(|c| c.target == *target)
                .cloned()
        };
        if let Some(h) = &self.home
            && let Some(c) = find_in_shelves(&h.shelves)
        {
            return Some(c);
        }
        if let Some(e) = &self.explore
            && let Some(c) = e.new_albums.iter().chain(e.charts.iter()).find(|c| c.target == *target)
        {
            return Some(c.clone());
        }
        if let Some(s) = &self.search
            && let Some(c) = s
                .albums
                .iter()
                .chain(s.playlists.iter())
                .chain(s.community.iter())
                .chain(s.podcasts.iter())
                .find(|c| c.target == *target)
        {
            return Some(c.clone());
        }
        if let Some(a) = &self.artist
            && let Some(c) = a
                .releases
                .iter()
                .flat_map(|r| r.cards.iter())
                .chain(a.playlists.iter())
                .chain(a.library.iter())
                .find(|c| c.target == *target)
        {
            return Some(c.clone());
        }
        if let Some(m) = &self.mood
            && let Some(c) = find_in_shelves(&m.shelves)
        {
            return Some(c);
        }
        None
    }

    /// Synchronize the global `saved::EXTERNAL_*` sets from `self.saved_external`.
    pub(super) fn sync_saved_external_index(&self) {
        super::saved::set_external(
            self.saved_external.iter().filter_map(|c| match &c.target {
                Target::Album(id) => Some(id.as_str()),
                _ => None,
            }),
            self.saved_external.iter().filter_map(|c| match &c.target {
                Target::Playlist(id) => Some(id.as_str()),
                _ => None,
            }),
        );
    }

    /// Merge locally saved external albums/playlists into `lib` without duplicates.
    pub(super) fn merge_saved_external(&self, lib: &mut crate::backend::Library) {
        merge_external_cards_into_library(&self.saved_external, lib);
    }

    /// Apply an optimistic (or rolled-back) Save-to-Library / Remove-from-Library state change
    /// immediately across `self.library`, `self.sidebar_cache`, `saved::ALBUMS`, and `ytm::LIBRARY_TOGGLES`.
    pub(super) fn apply_library_save_local(&mut self, target: &Target, save: bool, card: Option<crate::model::Card>) {
        match target {
            Target::Playlist(id) => {
                super::saved::set_playlist(id, save);
                if let Some(lib) = &mut self.library {
                    if save {
                        if !lib.playlists.iter().any(|c| c.target == *target)
                            && let Some(c) = card.clone()
                        {
                            let pos = lib.playlists.iter().position(|x| !matches!(&x.target, Target::Playlist(p) if matches!(p.as_str(), "LM" | "SE"))).unwrap_or(lib.playlists.len());
                            lib.playlists.insert(pos, c);
                        }
                    } else {
                        lib.playlists.retain(|c| !matches!(&c.target, Target::Playlist(p) if p == id.as_str()));
                    }
                }
                if let Some(cache) = &mut self.sidebar_cache {
                    if save {
                        if !cache.iter().any(|c| c.target == *target)
                            && let Some(c) = card
                        {
                            let pos = cache.iter().position(|x| !matches!(&x.target, Target::Playlist(p) if matches!(p.as_str(), "LM" | "SE"))).unwrap_or(cache.len());
                            cache.insert(pos, c);
                        }
                    } else {
                        cache.retain(|c| !matches!(&c.target, Target::Playlist(p) if p == id.as_str()));
                    }
                }
            }
            Target::Album(id) => {
                super::saved::set_album(id, save);
                if let Some(lib) = &mut self.library {
                    if save {
                        if !lib.albums.iter().any(|c| c.target == *target)
                            && let Some(c) = card.clone()
                        {
                            lib.albums.insert(0, c);
                        }
                    } else {
                        lib.albums.retain(|c| !matches!(&c.target, Target::Album(a) if a == id.as_str()));
                    }
                }
                if let Some(cache) = &mut self.sidebar_cache {
                    if save {
                        if !cache.iter().any(|c| c.target == *target)
                            && let Some(c) = card
                        {
                            let pos = cache
                                .iter()
                                .position(|x| matches!(&x.target, Target::Album(_)))
                                .unwrap_or(cache.len());
                            cache.insert(pos, c);
                        }
                    } else {
                        cache.retain(|c| !matches!(&c.target, Target::Album(a) if a == id.as_str()));
                    }
                }
            }
            Target::Song(t) => {
                crate::ytm::set_in_library(&t.id, save);
            }
            Target::Artist(_) => {}
        }
    }
}

#[derive(Clone)]
struct LibrarySaveEntry {
    saved: bool,
    pending: bool,
    updated_at: Instant,
    card: Option<crate::model::Card>,
}

/// Optimistic state & anti-stale-overwrite guard for Save-to-Library / Remove-from-Library
/// across playlists, albums, and songs. Ensures the very first click takes effect immediately
/// and cannot be snapped back by YouTube Music's eventually-consistent library listing.
#[derive(Default)]
pub(super) struct LibrarySaves {
    entries: HashMap<String, LibrarySaveEntry>,
}

impl LibrarySaves {
    const GRACE: Duration = Duration::from_secs(18);

    fn key(target: &Target) -> String {
        match target {
            Target::Playlist(id) => format!("pl:{id}"),
            Target::Album(id) => format!("al:{id}"),
            Target::Song(t) => format!("song:{}", t.id),
            Target::Artist(id) => format!("ar:{id}"),
        }
    }

    /// Begin an optimistic save/remove. Returns `false` only if an identical request in the
    /// same direction is already in flight (deduplicates accidental rapid double-clicks).
    pub(super) fn start(&mut self, target: &Target, save: bool, card: Option<crate::model::Card>) -> bool {
        let k = Self::key(target);
        if let Some(cur) = self.entries.get(&k)
            && cur.pending
            && cur.saved == save
        {
            return false;
        }
        let keep_card = card.or_else(|| self.entries.get(&k).and_then(|e| e.card.clone()));
        self.entries.insert(
            k,
            LibrarySaveEntry {
                saved: save,
                pending: true,
                updated_at: Instant::now(),
                card: keep_card,
            },
        );
        true
    }

    /// Complete a backend `SaveToLibrary` reply. Returns `Some((revert_to, card))` if the call
    /// failed and the caller must roll back the optimistic UI state.
    pub(super) fn finish(&mut self, target: &Target, save: bool, ok: bool) -> Option<(bool, Option<crate::model::Card>)> {
        let k = Self::key(target);
        let Some(entry) = self.entries.get_mut(&k) else {
            return None;
        };
        // A newer opposite click superseded this reply: leave the newer click in charge.
        if entry.saved != save {
            return None;
        }
        entry.pending = false;
        entry.updated_at = Instant::now();
        if !ok {
            let card = entry.card.clone();
            self.entries.remove(&k);
            return Some((!save, card));
        }
        None
    }

    /// Active optimistic/grace-window override for `target`, if any.
    pub(super) fn override_for(&self, target: &Target) -> Option<bool> {
        let e = self.entries.get(&Self::key(target))?;
        (e.pending || e.updated_at.elapsed() < Self::GRACE).then_some(e.saved)
    }

    /// Authoritative saved status for a playlist/album combining active overrides and `library`.
    pub(super) fn is_saved_in_library(&self, target: &Target, lib: Option<&crate::backend::Library>) -> bool {
        if let Some(ov) = self.override_for(target) {
            return ov;
        }
        lib.is_some_and(|l| match target {
            Target::Album(_) => l.albums.iter().any(|c| c.target == *target),
            Target::Playlist(_) => l.playlists.iter().any(|c| c.target == *target),
            _ => false,
        })
    }

    /// Reconcile a freshly arrived `Resp::Library` against pending/recent local saves and removals
    /// so YouTube Music's eventual consistency never reverts the user's click.
    pub(super) fn reconcile_library(&mut self, lib: &mut crate::backend::Library) {
        let mut drop_keys = Vec::new();
        for (k, e) in &self.entries {
            let active = e.pending || e.updated_at.elapsed() < Self::GRACE;
            if !active {
                drop_keys.push(k.clone());
                continue;
            }
            if let Some(id) = k.strip_prefix("pl:") {
                let server_has = lib.playlists.iter().any(|c| matches!(&c.target, Target::Playlist(p) if p == id));
                if !e.pending && server_has == e.saved {
                    drop_keys.push(k.clone());
                } else if e.saved && !server_has {
                    if let Some(card) = e.card.clone() {
                        let pos = lib.playlists.iter().position(|x| !matches!(&x.target, Target::Playlist(p) if matches!(p.as_str(), "LM" | "SE"))).unwrap_or(lib.playlists.len());
                        lib.playlists.insert(pos, card);
                    }
                } else if !e.saved && server_has {
                    lib.playlists.retain(|c| !matches!(&c.target, Target::Playlist(p) if p == id));
                }
            } else if let Some(id) = k.strip_prefix("al:") {
                let server_has = lib.albums.iter().any(|c| matches!(&c.target, Target::Album(a) if a == id));
                if !e.pending && server_has == e.saved {
                    drop_keys.push(k.clone());
                } else if e.saved && !server_has {
                    if let Some(card) = e.card.clone() {
                        lib.albums.insert(0, card);
                    }
                } else if !e.saved && server_has {
                    lib.albums.retain(|c| !matches!(&c.target, Target::Album(a) if a == id));
                }
            }
        }
        for k in drop_keys {
            self.entries.remove(&k);
        }
    }
}

/// Subscribing and unsubscribing from artist pages: one at a time, and what each settled,
/// so an artist page asked for before a change can't undo it.
#[derive(Default)]
pub(super) struct Subscriptions {
    /// The one under way: its channel, and whether it subscribes.
    running: Option<(String, bool)>,
    /// Each channel's last change: where it stands, and when YouTube Music answered.
    settled: HashMap<String, (bool, Instant)>,
}

impl Subscriptions {
    pub(super) fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Starts one, unless another is under way.
    pub(super) fn start(&mut self, channel: &str, on: bool) -> bool {
        if self.busy() {
            return false;
        }
        self.running = Some((channel.to_owned(), on));
        true
    }

    /// Its answer, which lets the next one go: where the channel now stands.
    pub(super) fn finish(&mut self, channel: &str, on: bool, ok: bool) -> bool {
        self.running = None;
        let now = on == ok;
        self.settled.insert(channel.to_owned(), (now, Instant::now()));
        now
    }

    /// Whether an artist page asked for at `asked` shows the channel subscribed: as the
    /// page says, unless a change under way, or answered since, says otherwise.
    pub(super) fn shown(&self, channel: &str, says: bool, asked: Instant) -> bool {
        match (&self.running, self.settled.get(channel)) {
            (Some((c, on)), _) if c == channel => *on,
            (_, Some(&(on, at))) if asked < at => on,
            _ => says,
        }
    }
}

#[cfg(test)]
mod subscription_tests {
    use super::*;

    #[test]
    fn one_at_a_time() {
        let mut s = Subscriptions::default();
        assert!(s.start("UCa", true));
        assert!(s.busy());
        assert!(!s.start("UCa", false), "a click while one runs does nothing");
        assert!(!s.start("UCb", true));
        assert!(s.finish("UCa", true, true));
        assert!(!s.busy());
        assert!(s.start("UCb", true));
        // A failure lets the next one go too, and puts the old state back.
        assert!(!s.finish("UCb", true, false));
        assert!(!s.busy());
    }

    #[test]
    fn earlier_pages_dont_undo_a_change() {
        let mut s = Subscriptions::default();
        let before = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert!(s.shown("UCa", true, before), "nothing changed here: the page says");
        s.start("UCa", true);
        // Under way: what was asked, whenever the page was fetched.
        assert!(s.shown("UCa", false, before));
        assert!(s.shown("UCa", false, Instant::now()));
        assert!(!s.shown("UCb", false, before), "another channel: the page says");
        s.finish("UCa", true, true);
        assert!(s.shown("UCa", false, before), "asked before the answer: the answer stands");
        let after = Instant::now() + Duration::from_secs(1);
        assert!(!s.shown("UCa", false, after), "asked after it: the page says");
        // A refused unsubscribe leaves it subscribed, over a page from before it.
        s.start("UCa", false);
        s.finish("UCa", false, false);
        assert!(s.shown("UCa", false, before));
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;

    #[test]
    fn shares_youtube_music_urls() {
        let song = Track { id: "abc123".into(), title: String::new(), artists: vec![], ..Default::default() };
        assert_eq!(share_url(&Target::Song(song), false), "https://music.youtube.com/watch?v=abc123");
        assert_eq!(share_url(&Target::Playlist("PL123".into()), false), "https://music.youtube.com/playlist?list=PL123");
        // A podcast show is shared as its playlist.
        assert_eq!(share_url(&Target::Playlist("MPSPPL123".into()), false), "https://music.youtube.com/playlist?list=PL123");
        assert_eq!(share_url(&Target::Album("MPRE123".into()), false), "https://music.youtube.com/browse/MPRE123");
        assert_eq!(share_url(&Target::Artist("UC123".into()), false), "https://music.youtube.com/channel/UC123");
    }

    #[test]
    fn shares_plain_youtube_urls() {
        let song = Track { id: "abc123".into(), title: String::new(), artists: vec![], ..Default::default() };
        assert_eq!(share_url(&Target::Song(song), true), "https://www.youtube.com/watch?v=abc123");
        assert_eq!(share_url(&Target::Playlist("PL123".into()), true), "https://www.youtube.com/playlist?list=PL123");
        // A podcast show is shared as its playlist.
        assert_eq!(share_url(&Target::Playlist("MPSPPL123".into()), true), "https://www.youtube.com/playlist?list=PL123");
        assert_eq!(share_url(&Target::Artist("UC123".into()), true), "https://www.youtube.com/channel/UC123");
        // An album whose playlist no card or page has named stays on YouTube Music.
        assert_eq!(share_url(&Target::Album("MPREbNOTCACHED".into()), true), "https://music.youtube.com/browse/MPREbNOTCACHED");
    }

    #[test]
    fn plain_album_links_use_the_albums_youtube_playlist() {
        crate::ytm::remember_album_playlist("MPREbPLAINTEST", "OLAK5uy_test");
        assert_eq!(share_url(&Target::Album("MPREbPLAINTEST".into()), true), "https://www.youtube.com/playlist?list=OLAK5uy_test");
        // With the setting off, the album keeps its own YouTube Music page.
        assert_eq!(share_url(&Target::Album("MPREbPLAINTEST".into()), false), "https://music.youtube.com/browse/MPREbPLAINTEST");
    }

    #[test]
    fn uploaded_albums_and_artists_have_no_link_to_share() {
        assert!(!shareable(&Target::Artist("FEmusic_library_privately_owned_artist_detaila_po_CICr2crg7OWpchIIY29sZHBsYXk".into())));
        assert!(!shareable(&Target::Album("FEmusic_library_privately_owned_release_detailb_po_CICr2crg7OWpchIOZ2hvc3Qgc3Rvcmllcw".into())));
        assert!(shareable(&Target::Artist("UC123".into())));
        assert!(shareable(&Target::Album("MPRE123".into())));
    }

    #[test]
    fn library_saves_applies_on_first_click_and_shields_against_stale_server_reload() {
        let mut saves = LibrarySaves::default();
        let pl = Target::Playlist("PLtop100".into());
        let card = crate::model::Card {
            title: "100 video".into(),
            subtitle: "Chart".into(),
            thumbs: Vec::new(),
            target: pl.clone(),
            round: false,
            wide: false,
            album: None,
            links: Vec::new(),
        };
        let mut lib = crate::backend::Library {
            playlists: vec![card.clone()],
            albums: Vec::new(),
            artists: Vec::new(),
            podcasts: Vec::new(),
            playlists_failed: false,
            albums_failed: false,
            artists_failed: false,
        };

        assert!(saves.start(&pl, false, Some(card.clone())));
        assert!(!saves.start(&pl, false, Some(card.clone())), "duplicate click while pending must be ignored");
        assert!(!saves.is_saved_in_library(&pl, Some(&lib)), "override must immediately show removed");

        assert!(saves.finish(&pl, false, true).is_none());
        saves.reconcile_library(&mut lib);
        assert!(lib.playlists.is_empty(), "stale server reload must NOT restore a just-removed playlist");

        assert!(saves.start(&pl, true, Some(card.clone())));
        assert!(saves.is_saved_in_library(&pl, Some(&lib)));
        assert!(saves.finish(&pl, true, true).is_none());
        let mut stale_empty = crate::backend::Library {
            playlists: Vec::new(),
            albums: Vec::new(),
            artists: Vec::new(),
            podcasts: Vec::new(),
            playlists_failed: false,
            albums_failed: false,
            artists_failed: false,
        };
        saves.reconcile_library(&mut stale_empty);
        assert_eq!(stale_empty.playlists.len(), 1, "stale server reload must NOT wipe out a just-saved playlist");

        let al = Target::Album("MPREb_test".into());
        assert!(saves.start(&al, true, None));
        let rollback = saves.finish(&al, true, false);
        assert!(matches!(rollback, Some((false, None))));
        assert_eq!(saves.override_for(&al), None);
    }

    #[test]
    fn external_saved_albums_merge_into_library_without_duplicates() {
        let ext_album = crate::model::Card {
            title: "HVL".into(),
            subtitle: "Apple Music • RPT MCK".into(),
            thumbs: Vec::new(),
            target: Target::Album("am_al:172839405:vn".into()),
            round: false,
            wide: false,
            album: None,
            links: Vec::new(),
        };
        let ytm_album = crate::model::Card {
            title: "YTM Album".into(),
            subtitle: "Artist".into(),
            thumbs: Vec::new(),
            target: Target::Album("MPREb_123".into()),
            round: false,
            wide: false,
            album: None,
            links: Vec::new(),
        };
        let mut lib = crate::backend::Library {
            playlists: Vec::new(),
            albums: vec![ytm_album],
            artists: Vec::new(),
            podcasts: Vec::new(),
            playlists_failed: false,
            albums_failed: false,
            artists_failed: false,
        };
        merge_external_cards_into_library(&[ext_album.clone()], &mut lib);
        assert_eq!(lib.albums.len(), 2);
        assert_eq!(lib.albums[0].target, ext_album.target);
        // Merging again must not duplicate.
        merge_external_cards_into_library(&[ext_album], &mut lib);
        assert_eq!(lib.albums.len(), 2);
    }
}

fn merge_external_cards_into_library(saved: &[crate::model::Card], lib: &mut crate::backend::Library) {
    for c in saved.iter().rev() {
        match &c.target {
            Target::Album(_) => {
                if !lib.albums.iter().any(|x| x.target == c.target) {
                    lib.albums.insert(0, c.clone());
                }
            }
            Target::Playlist(_) => {
                if !lib.playlists.iter().any(|x| x.target == c.target) {
                    let pos = lib
                        .playlists
                        .iter()
                        .position(|x| !matches!(&x.target, Target::Playlist(p) if matches!(p.as_str(), "LM" | "SE")))
                        .unwrap_or(lib.playlists.len());
                    lib.playlists.insert(pos, c.clone());
                }
            }
            _ => {}
        }
    }
}
