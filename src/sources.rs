//! Multi-source music feeds and search aggregation:
//! - YouTube Music tab (`www.youtube.com`, channel `UC-9-kyTW8ZkZNDHQJ6FgpwQ` + YouTube Search)
//! - Apple Music (`rss.marketingtools.apple.com` real-time Top Songs charts)
//! - Deezer (`api.deezer.com/chart` real-time Top Tracks charts)
//! - SoundCloud (`api-v2.soundcloud.com/charts` real-time Trending charts)
//! - Spotify (anonymous Pathfinder `fetchPlaylist` charts + `searchDesktop`)
//! - Zing MP3 (`mp3.zing.vn` real-time charts/streams + `ac.zingmp3.vn` search)
//!
//! Search results from all sources are merged and deduplicated so overlapping tracks,
//! videos, or playlists appear only once.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::backend::Collection;
use crate::locale::Locale;
use crate::model::{Card, Link, Shelf, ShelfAction, ShelfKind, ShelfMore, Target, Thumb, Track};
use crate::transfer::spotify;

const YT_MUSIC_CHANNEL: &str = "UC-9-kyTW8ZkZNDHQJ6FgpwQ";
const YT_WEB_VERSION: &str = "2.20261201.00.00";
const YT_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

const SOURCE_TIMEOUT: Duration = Duration::from_secs(11);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(7);
const HOME_CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// Public Spotify editorial playlists shown on Home (`VN` first when `gl == "VN"`).
const SPOTIFY_PLAYLISTS_VN: &[&str] = &[
    "37i9dQZEVXbLdGSmz6xilI", // Top 50 - Vietnam
    "37i9dQZF1DX0F4i7Q9pshJ", // Hot Hits Vietnam
    "37i9dQZF1DX4g8Gs5nUhpp", // V-Pop Không Thể Thiếu
    "37i9dQZF1DX5HzXEElAlcz", // Thiên Hạ Nghe Gì
    "37i9dQZF1DXcBWIGoYBM5M", // Today's Top Hits
    "37i9dQZEVXbMDoHDwVN2tF", // Top 50 - Global
    "37i9dQZEVXbL1G1MbHn3uZ", // Viral 50 - Vietnam
    "37i9dQZF1DX4WYpdgoIcn6", // Chill Hits
    "37i9dQZEVXbLRQDuF5jeBp", // Top 50 - USA
    "37i9dQZEVXbLiRSasKsNU9", // Viral 50 - Global
];

const SPOTIFY_PLAYLISTS_GLOBAL: &[&str] = &[
    "37i9dQZF1DXcBWIGoYBM5M", // Today's Top Hits
    "37i9dQZEVXbMDoHDwVN2tF", // Top 50 - Global
    "37i9dQZEVXbLRQDuF5jeBp", // Top 50 - USA
    "37i9dQZF1DX0XUsuxWHRQd", // RapCaviar
    "37i9dQZEVXbLiRSasKsNU9", // Viral 50 - Global
    "37i9dQZF1DX4WYpdgoIcn6", // Chill Hits
    "37i9dQZF1DX4dyzvuaRJ0n", // mint (Dance/Electronic)
    "37i9dQZF1DX4o1oenSJRJd", // All Out 2000s
    "37i9dQZF1DX10zKzsJ2jva", // Viva Latino
    "37i9dQZF1DX9tPFwDMOaN1", // K-Pop ON!
];

/// Returns `true` when `id` refers to an external chart, album, or playlist handled by [`SourcesHub`].
pub fn is_external_collection_id(id: &str) -> bool {
    id.starts_with("sp_pl:")
        || id.starts_with("sp_chart:")
        || id.starts_with("am_chart:")
        || id.starts_with("am_al:")
        || id.starts_with("dz_chart:")
        || id.starts_with("dz_pl:")
        || id.starts_with("sc_chart:")
        || id.starts_with("zg_chart:")
        || id.starts_with("rec_mix:")
}

struct CachedHome {
    at: Instant,
    key: String,
    shelves: Vec<Shelf>,
}

struct CachedChart {
    at: Instant,
    id: String,
    title: String,
    subtitle: String,
    tracks: Vec<Track>,
}

impl CachedChart {
    fn to_collection(&self) -> Collection {
        chart_collection(self.id.clone(), self.title.clone(), self.subtitle.clone(), self.tracks.clone())
    }
}

/// Shared state across home loads, searches, and external playlist/chart opens.
pub struct SourcesHub {
    spotify: tokio::sync::Mutex<Option<Arc<spotify::Client>>>,
    sc_client_id: tokio::sync::Mutex<Option<String>>,
    home_cache: tokio::sync::Mutex<Option<CachedHome>>,
    chart_cache: tokio::sync::Mutex<HashMap<String, CachedChart>>,
}

impl SourcesHub {
    pub fn new() -> Self {
        Self {
            spotify: tokio::sync::Mutex::new(None),
            sc_client_id: tokio::sync::Mutex::new(None),
            home_cache: tokio::sync::Mutex::new(None),
            chart_cache: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    async fn cache_chart(&self, col: Collection) -> Collection {
        let entry = CachedChart {
            at: Instant::now(),
            id: col.id.clone(),
            title: col.title.clone(),
            subtitle: col.subtitle.clone(),
            tracks: col.tracks.clone(),
        };
        self.chart_cache.lock().await.insert(entry.id.clone(), entry);
        col
    }

    async fn cached_chart(&self, id: &str) -> Option<Collection> {
        let guard = self.chart_cache.lock().await;
        guard
            .get(id)
            .filter(|c| c.at.elapsed() < HOME_CACHE_TTL)
            .map(CachedChart::to_collection)
    }

    async fn spotify_client(&self, data_dir: &Path) -> Result<Arc<spotify::Client>> {
        let mut guard = self.spotify.lock().await;
        if let Some(c) = guard.as_ref() {
            return Ok(Arc::clone(c));
        }
        let client = Arc::new(spotify::Client::connect(None, data_dir).await?);
        *guard = Some(Arc::clone(&client));
        Ok(client)
    }

    async fn drop_spotify_client(&self) {
        *self.spotify.lock().await = None;
    }

    /// Fetch the integrated Home shelves (`Âm nhạc YouTube`, `Apple Music`, `Deezer`,
    /// `SoundCloud`, `Spotify`, `Zing MP3`) in parallel, cached for [`HOME_CACHE_TTL`]
    /// per `(hl, gl)` so tab switches are instant.
    pub async fn home_shelves(&self, http: &reqwest::Client, data_dir: &Path, locale: Locale) -> Vec<Shelf> {
        let cache_key = format!("{}-{}", locale.hl, locale.gl);
        {
            let guard = self.home_cache.lock().await;
            if let Some(c) = guard.as_ref()
                && c.key == cache_key
                && c.at.elapsed() < HOME_CACHE_TTL
                && !c.shelves.is_empty()
            {
                return c.shelves.clone();
            }
        }

        let yt_fut = tokio::time::timeout(SOURCE_TIMEOUT, youtube_music_shelf(http, locale));
        let am_fut = tokio::time::timeout(SOURCE_TIMEOUT, self.apple_music_home_shelves(http, locale));
        let dz_fut = tokio::time::timeout(SOURCE_TIMEOUT, self.deezer_home_shelves(http));
        let sc_fut = tokio::time::timeout(SOURCE_TIMEOUT, self.soundcloud_home_shelves(http));
        let sp_fut = tokio::time::timeout(SOURCE_TIMEOUT, self.spotify_home_shelves(data_dir, locale));
        let zg_fut = tokio::time::timeout(SOURCE_TIMEOUT, self.zing_home_shelves(http));

        let (yt_res, am_res, dz_res, sc_res, sp_res, zg_res) =
            tokio::join!(yt_fut, am_fut, dz_fut, sc_fut, sp_fut, zg_fut);

        let mut out = Vec::new();
        match yt_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: YouTube Music home shelf failed: {e:#}"),
            Err(_) => log::warn!("sources: YouTube Music home shelf timed out"),
        }
        match am_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: Apple Music home shelf failed: {e:#}"),
            Err(_) => log::warn!("sources: Apple Music home shelf timed out"),
        }
        match dz_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: Deezer home shelf failed: {e:#}"),
            Err(_) => log::warn!("sources: Deezer home shelf timed out"),
        }
        match sc_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: SoundCloud home shelf failed: {e:#}"),
            Err(_) => log::warn!("sources: SoundCloud home shelf timed out"),
        }
        match sp_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: Spotify home shelves failed: {e:#}"),
            Err(_) => log::warn!("sources: Spotify home shelves timed out"),
        }
        match zg_res {
            Ok(Ok(s)) => out.extend(s),
            Ok(Err(e)) => log::warn!("sources: Zing MP3 home shelf failed: {e:#}"),
            Err(_) => log::warn!("sources: Zing MP3 home shelf timed out"),
        }

        if !out.is_empty() {
            *self.home_cache.lock().await = Some(CachedHome { at: Instant::now(), key: cache_key, shelves: out.clone() });
        }
        out
    }

    async fn soundcloud_client_id(&self, http: &reqwest::Client) -> Result<String> {
        {
            let guard = self.sc_client_id.lock().await;
            if let Some(cid) = guard.as_ref() {
                return Ok(cid.clone());
            }
        }
        let cid = discover_soundcloud_client_id(http).await?;
        *self.sc_client_id.lock().await = Some(cid.clone());
        Ok(cid)
    }

    async fn apple_music_home_shelves(&self, http: &reqwest::Client, locale: Locale) -> Result<Vec<Shelf>> {
        let (shelves, chart) = fetch_apple_music_home(http, locale).await?;
        if let Some(c) = chart {
            self.cache_chart(c).await;
        }
        Ok(shelves)
    }

    async fn deezer_home_shelves(&self, http: &reqwest::Client) -> Result<Vec<Shelf>> {
        let (shelves, chart) = fetch_deezer_home(http).await?;
        if let Some(c) = chart {
            self.cache_chart(c).await;
        }
        Ok(shelves)
    }

    async fn zing_home_shelves(&self, http: &reqwest::Client) -> Result<Vec<Shelf>> {
        let (shelves, chart) = fetch_zing_home(http).await?;
        if let Some(c) = chart {
            self.cache_chart(c).await;
        }
        Ok(shelves)
    }

    async fn soundcloud_home_shelves(&self, http: &reqwest::Client) -> Result<Vec<Shelf>> {
        let cid = self.soundcloud_client_id(http).await?;
        let (shelves, chart) = match fetch_soundcloud_trending(http, &cid).await {
            Ok(res) => res,
            Err(first_err) => {
                // Public web `client_id` rotates occasionally; clear cache and retry once.
                *self.sc_client_id.lock().await = None;
                let fresh = match discover_soundcloud_client_id(http).await {
                    Ok(c) if c != cid => c,
                    _ => return Err(first_err),
                };
                *self.sc_client_id.lock().await = Some(fresh.clone());
                fetch_soundcloud_trending(http, &fresh).await?
            }
        };
        if let Some(c) = chart {
            self.cache_chart(c).await;
        }
        Ok(shelves)
    }

    async fn spotify_home_shelves(&self, data_dir: &Path, locale: Locale) -> Result<Vec<Shelf>> {
        let client = self.spotify_client(data_dir).await?;
        let is_vn = locale.gl.eq_ignore_ascii_case("VN");
        let ids = if is_vn { SPOTIFY_PLAYLISTS_VN } else { SPOTIFY_PLAYLISTS_GLOBAL };
        let region_key = if is_vn { "vn" } else { "global" };

        let mut futs = Vec::with_capacity(ids.len());
        for &id in ids {
            let c = Arc::clone(&client);
            futs.push(async move {
                let res = c.playlist(id, |_, _| {}).await;
                (id, res)
            });
        }
        let results = futures_util::future::join_all(futs).await;

        let mut song_pool: Vec<Track> = Vec::new();
        let mut seen_tracks: Vec<Track> = Vec::new();
        let mut cards: Vec<Card> = Vec::new();

        for (id, res) in results {
            match res {
                Ok(pl) => {
                    let cover_thumbs = pl.art.map(|url| vec![Thumb { url, width: 300, height: 300 }]).unwrap_or_default();
                    let subtitle = crate::tr!("status-songs", count = pl.tracks.len() as u64);
                    cards.push(Card {
                        title: pl.name.clone(),
                        subtitle,
                        thumbs: cover_thumbs,
                        target: Target::Playlist(format!("sp_pl:{id}")),
                        round: false,
                        links: Vec::new(),
                        album: None,
                        wide: false,
                    });
                    for t in pl.tracks.into_iter().take(20) {
                        let model_track = spotify_track_to_model(t);
                        if !seen_tracks.iter().any(|existing| is_same_track(existing, &model_track)) {
                            seen_tracks.push(model_track.clone());
                            song_pool.push(model_track);
                        }
                    }
                }
                Err(e) => {
                    log::debug!("sources: Spotify playlist {id} failed: {e:#}");
                }
            }
        }

        if cards.is_empty() && song_pool.is_empty() {
            // Drop cached token in case it went stale so the next refresh reconnects cleanly.
            self.drop_spotify_client().await;
            anyhow::bail!("no public Spotify playlists loaded");
        }

        let mut shelves = Vec::new();
        if !song_pool.is_empty() {
            let chart_id = format!("sp_chart:{region_key}");
            let full_tracks = song_pool.clone();
            self.cache_chart(chart_collection(
                chart_id.clone(),
                crate::tr!("nav-spotify-charts").to_owned(),
                "Muziz Hits • Top 50".to_owned(),
                full_tracks,
            ))
            .await;
            song_pool.truncate(48);
            shelves.push(Shelf {
                title: crate::tr!("nav-spotify-charts").to_owned(),
                strapline: Some("MUZIZ HITS".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more: Some(ShelfMore {
                    label: crate::tr!("nav-see-more").to_owned(),
                    action: ShelfAction::Open(Target::Playlist(chart_id)),
                }),
                kind: ShelfKind::Songs { tracks: song_pool, rows: 4 },
            });
        }
        if !cards.is_empty() {
            let more = cards.first().map(|c| ShelfMore {
                label: crate::tr!("nav-see-more").to_owned(),
                action: ShelfAction::Open(c.target.clone()),
            });
            shelves.push(Shelf {
                title: crate::tr!("nav-spotify-playlists").to_owned(),
                strapline: Some("MUZIZ MIX".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more,
                kind: ShelfKind::Cards(cards),
            });
        }
        Ok(shelves)
    }

    /// Collect ALL trending songs across every integrated source (**Apple Music**, **Spotify**,
    /// **YouTube Music**, **Zing MP3**, **Deezer**, **SoundCloud**) and interleave them cleanly
    /// without duplicates for the Home **MY ALBUM** hero block.
    pub async fn all_trending_tracks(&self, locale: Locale, ytm_tracks: Vec<Track>, extra_shelves: &[Shelf]) -> Vec<Track> {
        let is_vn = locale.gl.eq_ignore_ascii_case("VN");
        let am_id = if is_vn { "am_chart:vn" } else { "am_chart:us" };
        let sp_id = if is_vn { "sp_chart:vn" } else { "sp_chart:global" };

        let extract_from_shelf = |prefix: &str| -> Vec<Track> {
            for s in extra_shelves {
                let matches_prefix = matches!(
                    s.more.as_ref().map(|m| &m.action),
                    Some(ShelfAction::Open(Target::Playlist(id))) if id.starts_with(prefix)
                );
                if !matches_prefix {
                    continue;
                }
                match &s.kind {
                    ShelfKind::Songs { tracks, .. } if !tracks.is_empty() => return tracks.clone(),
                    ShelfKind::Cards(cards) => {
                        let songs: Vec<Track> = cards
                            .iter()
                            .filter_map(|c| match &c.target {
                                Target::Song(t) => Some(t.clone()),
                                _ => None,
                            })
                            .collect();
                        if !songs.is_empty() {
                            return songs;
                        }
                    }
                    _ => {}
                }
            }
            Vec::new()
        };

        let am = match self.cached_chart(am_id).await {
            Some(c) if !c.tracks.is_empty() => c.tracks,
            _ => extract_from_shelf("am_chart:"),
        };
        let sp = match self.cached_chart(sp_id).await {
            Some(c) if !c.tracks.is_empty() => c.tracks,
            _ => extract_from_shelf("sp_chart:"),
        };
        let zg = match self.cached_chart("zg_chart:vn").await {
            Some(c) if !c.tracks.is_empty() => c.tracks,
            _ => extract_from_shelf("zg_chart:"),
        };
        let dz = match self.cached_chart("dz_chart:0").await {
            Some(c) if !c.tracks.is_empty() => c.tracks,
            _ => extract_from_shelf("dz_chart:"),
        };
        let sc = match self.cached_chart("sc_chart:trending").await {
            Some(c) if !c.tracks.is_empty() => c.tracks,
            _ => extract_from_shelf("sc_chart:"),
        };

        merge_all_trending_tracks(am, sp, ytm_tracks, zg, dz, sc)
    }

    pub async fn cache_recommended_mix(&self, id: String, title: String, subtitle: String, tracks: Vec<Track>) {
        let col = chart_collection(id, title, subtitle, tracks);
        let _ = self.cache_chart(col).await;
    }

    /// Resolve any external chart, album, or playlist (`sp_pl:*`, `sp_chart:*`, `am_chart:*`,
    /// `am_al:*`, `dz_chart:*`, `dz_pl:*`, `sc_chart:*`, `zg_chart:*`) into a full playable [`Collection`].
    pub async fn external_collection(&self, http: &reqwest::Client, data_dir: &Path, locale: Locale, id: &str) -> Result<Collection> {
        if let Some(cached) = self.cached_chart(id).await {
            return Ok(cached);
        }
        if let Some(sp_id) = id.strip_prefix("sp_pl:") {
            return self.spotify_collection(data_dir, sp_id).await;
        }
        if let Some(region) = id.strip_prefix("sp_chart:") {
            let loc = if region == "vn" { Locale { hl: locale.hl, gl: "VN" } } else { Locale { hl: locale.hl, gl: "US" } };
            let _ = self.spotify_home_shelves(data_dir, loc).await?;
            return self.cached_chart(id).await.context("Spotify chart is empty");
        }
        if let Some(cc) = id.strip_prefix("am_chart:") {
            let loc = Locale { hl: locale.hl, gl: if cc.eq_ignore_ascii_case("vn") { "VN" } else { "US" } };
            let (_, chart) = fetch_apple_music_home(http, loc).await?;
            let col = chart.context("Apple Music chart is empty")?;
            return Ok(self.cache_chart(col).await);
        }
        if let Some(rest) = id.strip_prefix("am_al:") {
            let (album_id, cc) = rest.split_once(':').unwrap_or((rest, if locale.gl.eq_ignore_ascii_case("VN") { "vn" } else { "us" }));
            return fetch_apple_music_album(http, album_id, cc).await;
        }
        if id.starts_with("dz_chart:") {
            let (_, chart) = fetch_deezer_home(http).await?;
            let col = chart.context("Deezer chart is empty")?;
            return Ok(self.cache_chart(col).await);
        }
        if let Some(pl_id) = id.strip_prefix("dz_pl:") {
            return fetch_deezer_playlist(http, pl_id).await;
        }
        if id.starts_with("sc_chart:") {
            let _ = self.soundcloud_home_shelves(http).await?;
            return self.cached_chart(id).await.context("SoundCloud chart is empty");
        }
        if id.starts_with("zg_chart:") {
            let (_, chart) = fetch_zing_home(http).await?;
            let col = chart.context("Zing MP3 chart is empty")?;
            return Ok(self.cache_chart(col).await);
        }
        if id.starts_with("rec_mix:") {
            anyhow::bail!("recommended mix expired; refresh Home to rebuild");
        }
        anyhow::bail!("unknown external collection id: {id}")
    }

    pub async fn spotify_collection(&self, data_dir: &Path, playlist_id: &str) -> Result<Collection> {
        let client = self.spotify_client(data_dir).await?;
        let pl = match client.playlist(playlist_id, |_, _| {}).await {
            Ok(p) => p,
            Err(_) => {
                self.drop_spotify_client().await;
                let fresh = self.spotify_client(data_dir).await?;
                fresh.playlist(playlist_id, |_, _| {}).await?
            }
        };
        let count = pl.tracks.len() as u64;
        let tracks: Vec<Track> = pl.tracks.into_iter().map(spotify_track_to_model).collect();
        let thumbs = pl.art.map(|url| vec![Thumb { url, width: 300, height: 300 }]).unwrap_or_default();
        let set_ids = vec![None; tracks.len()];
        Ok(Collection {
            id: format!("sp_pl:{playlist_id}"),
            is_album: false,
            save_id: None,
            mix: None,
            title: pl.name,
            subtitle: crate::tr!("transfer-playlist").to_owned(),
            artists: Vec::new(),
            description: None,
            thumbs,
            tracks,
            set_ids,
            count: Some(count),
            owned: false,
            sorts: Vec::new(),
        })
    }

    pub async fn soundcloud_search(&self, http: &reqwest::Client, query: &str) -> Result<Vec<Track>> {
        let cid = self.soundcloud_client_id(http).await?;
        match fetch_soundcloud_search(http, query, &cid).await {
            Ok(tracks) => Ok(tracks),
            Err(first_err) => {
                *self.sc_client_id.lock().await = None;
                let fresh = match discover_soundcloud_client_id(http).await {
                    Ok(c) if c != cid => c,
                    _ => return Err(first_err),
                };
                *self.sc_client_id.lock().await = Some(fresh.clone());
                fetch_soundcloud_search(http, query, &fresh).await
            }
        }
    }

    pub async fn spotify_search(&self, data_dir: &Path, query: &str) -> Result<(Vec<Track>, Vec<Card>)> {
        let client = self.spotify_client(data_dir).await?;
        let v = match tokio::time::timeout(SEARCH_TIMEOUT, client.search_desktop(query, 40)).await {
            Ok(Ok(v)) => v,
            Ok(Err(_)) | Err(_) => {
                self.drop_spotify_client().await;
                return Ok((Vec::new(), Vec::new()));
            }
        };
        Ok(parse_spotify_search(&v))
    }
}

/// Search all external sources (`Apple Music`, `Spotify`, `Deezer`, `SoundCloud`, `Zing MP3`,
/// `YouTube Web`, `YouTube Karaoke`) concurrently for `query`.
pub struct ExternalSearch {
    pub apple_music_tracks: Vec<Track>,
    pub apple_music_albums: Vec<Card>,
    pub spotify_tracks: Vec<Track>,
    pub spotify_playlists: Vec<Card>,
    pub deezer_tracks: Vec<Track>,
    pub deezer_playlists: Vec<Card>,
    pub soundcloud_tracks: Vec<Track>,
    pub zing_tracks: Vec<Track>,
    pub yt_videos: Vec<Track>,
    pub yt_videos_more: Option<String>,
    pub karaoke_videos: Vec<Track>,
}

pub async fn search_external(hub: &SourcesHub, http: &reqwest::Client, data_dir: &Path, query: &str, locale: Locale) -> ExternalSearch {
    let want_karaoke = is_karaoke_query(query);
    let am_on = crate::source_health::music_enabled("apple_music");
    let sp_on = crate::source_health::music_enabled("spotify");
    let dz_on = crate::source_health::music_enabled("deezer");
    let sc_on = crate::source_health::music_enabled("soundcloud");
    let zg_on = crate::source_health::music_enabled("zing_mp3");

    let am_fut = async {
        if !am_on { return Ok(Ok(Vec::new())); }
        let res = tokio::time::timeout(SEARCH_TIMEOUT, apple_music_search(http, query, locale)).await;
        match &res {
            Ok(Ok(_)) => crate::source_health::record_ok("apple_music"),
            _ => crate::source_health::record_fail("apple_music"),
        }
        res
    };
    let am_al_fut = async {
        if !am_on { return Ok(Ok(Vec::new())); }
        tokio::time::timeout(SEARCH_TIMEOUT, apple_music_album_search(http, query, locale)).await
    };
    let sp_fut = async {
        if !sp_on { return Ok(Ok((Vec::new(), Vec::new()))); }
        let res = tokio::time::timeout(SEARCH_TIMEOUT, hub.spotify_search(data_dir, query)).await;
        match &res {
            Ok(Ok(_)) => crate::source_health::record_ok("spotify"),
            _ => crate::source_health::record_fail("spotify"),
        }
        res
    };
    let dz_fut = async {
        if !dz_on { return Ok(Ok(Vec::new())); }
        let res = tokio::time::timeout(SEARCH_TIMEOUT, deezer_search(http, query)).await;
        match &res {
            Ok(Ok(_)) => crate::source_health::record_ok("deezer"),
            _ => crate::source_health::record_fail("deezer"),
        }
        res
    };
    let dz_pl_fut = async {
        if !dz_on { return Ok(Ok(Vec::new())); }
        tokio::time::timeout(SEARCH_TIMEOUT, deezer_playlist_search(http, query)).await
    };
    let sc_fut = async {
        if !sc_on { return Ok(Ok(Vec::new())); }
        let res = tokio::time::timeout(SEARCH_TIMEOUT, hub.soundcloud_search(http, query)).await;
        match &res {
            Ok(Ok(_)) => crate::source_health::record_ok("soundcloud"),
            _ => crate::source_health::record_fail("soundcloud"),
        }
        res
    };
    let zg_fut = async {
        if !zg_on { return Ok(Ok(Vec::new())); }
        let res = tokio::time::timeout(SEARCH_TIMEOUT, zing_search(http, query)).await;
        match &res {
            Ok(Ok(_)) => crate::source_health::record_ok("zing_mp3"),
            _ => crate::source_health::record_fail("zing_mp3"),
        }
        res
    };
    let yt_fut = tokio::time::timeout(SEARCH_TIMEOUT, youtube_search_page(http, query, locale));
    let kara_fut = async {
        if want_karaoke {
            Ok(Vec::new())
        } else {
            let kq = format!("{} karaoke", query.trim());
            tokio::time::timeout(SEARCH_TIMEOUT, youtube_search(http, &kq, locale)).await.unwrap_or(Ok(Vec::new()))
        }
    };

    let (am_res, am_al_res, sp_res, dz_res, dz_pl_res, sc_res, zg_res, yt_res, kara_res) =
        tokio::join!(am_fut, am_al_fut, sp_fut, dz_fut, dz_pl_fut, sc_fut, zg_fut, yt_fut, kara_fut);
    let apple_music_tracks = am_res.ok().and_then(Result::ok).unwrap_or_default();
    let apple_music_albums = am_al_res.ok().and_then(Result::ok).unwrap_or_default();
    let (spotify_tracks, spotify_playlists) = sp_res.ok().and_then(Result::ok).unwrap_or_default();
    let deezer_tracks = dz_res.ok().and_then(Result::ok).unwrap_or_default();
    let deezer_playlists = dz_pl_res.ok().and_then(Result::ok).unwrap_or_default();
    let soundcloud_tracks = sc_res.ok().and_then(Result::ok).unwrap_or_default();
    let zing_tracks = zg_res.ok().and_then(Result::ok).unwrap_or_default();
    let yt_page = yt_res.ok().and_then(Result::ok).unwrap_or_default();
    let yt_videos = yt_page.tracks;
    let yt_videos_more = yt_page.continuation;
    let karaoke_videos = if want_karaoke {
        let mut seen = HashSet::new();
        yt_videos.iter().filter(|t| seen.insert(t.id.clone())).cloned().collect()
    } else {
        let mut seen = HashSet::new();
        kara_res
            .unwrap_or_default()
            .into_iter()
            .chain(yt_videos.iter().filter(|t| is_karaoke_track(t)).cloned())
            .filter(|t| is_karaoke_track(t) && seen.insert(t.id.clone()))
            .collect()
    };
    ExternalSearch {
        apple_music_tracks,
        apple_music_albums,
        spotify_tracks,
        spotify_playlists,
        deezer_tracks,
        deezer_playlists,
        soundcloud_tracks,
        zing_tracks,
        yt_videos,
        yt_videos_more,
        karaoke_videos,
    }
}

// ------------------------------------------------------------------ YouTube Music tab

fn yt_shelf_title(shelf: &Value) -> Option<String> {
    let t = &shelf["title"];
    if let Some(s) = t["simpleText"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(s.to_owned());
    }
    let joined: String = t["runs"]
        .as_array()?
        .iter()
        .filter_map(|r| r["text"].as_str())
        .collect();
    let trimmed = joined.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_youtube_music_featured_shelves(resp: &Value) -> Vec<Shelf> {
    let rich = resp["contents"]["twoColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["richGridRenderer"]["contents"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();

    let mut biggest_hits: Option<Shelf> = None;
    let mut new_trending: Option<Shelf> = None;

    for sec in rich {
        let shelf = &sec["richSectionRenderer"]["content"]["richShelfRenderer"];
        let Some(title) = yt_shelf_title(shelf) else { continue };
        let folded = crate::recommend::fold_vi_ascii(&title);
        let items = shelf["contents"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut cards = Vec::new();
        let mut seen_ids = HashSet::new();
        for item in items {
            let lm = &item["richItemRenderer"]["content"]["lockupViewModel"];
            let Some(cid) = lm["contentId"].as_str().filter(|s| !s.is_empty()) else { continue };
            let ctype = lm["contentType"].as_str().unwrap_or_default();
            if !seen_ids.insert(cid.to_owned()) {
                continue;
            }
            if let Some(card) = parse_yt_lockup(lm, cid, ctype) {
                cards.push(card);
            }
        }
        if cards.is_empty() {
            continue;
        }
        let is_hits = folded.contains("dinh dam")
            || folded.contains("biggest hits")
            || folded.contains("today's hits")
            || cards.iter().any(|c| c.title.eq_ignore_ascii_case("The Hit List") || c.title.eq_ignore_ascii_case("Pop Certified"));
        let is_new_trending = folded.contains("moi va thinh hanh")
            || folded.contains("new & trending")
            || folded.contains("new and trending")
            || cards.iter().any(|c| c.title.eq_ignore_ascii_case("RELEASED"));

        let make_shelf = |title: String, cards: Vec<Card>| Shelf {
            title,
            strapline: Some("MUZIZ".to_owned()),
            strap_thumb: None,
            own: false,
            speed_dial: false,
            more: None,
            kind: ShelfKind::Cards(cards),
        };

        if is_hits && biggest_hits.is_none() {
            biggest_hits = Some(make_shelf(title, cards));
        } else if is_new_trending && new_trending.is_none() {
            new_trending = Some(make_shelf(title, cards));
        }
    }

    let mut out = Vec::with_capacity(2);
    if let Some(s) = biggest_hits {
        out.push(s);
    }
    if let Some(s) = new_trending {
        out.push(s);
    }
    out
}

/// Build the 2 featured shelves from YouTube's official Music channel (`UC-9-kyTW8ZkZNDHQJ6FgpwQ/featured`):
/// `"Những bản nhạc đình đám nhất hiện nay"` (Today's Biggest Hits) and
/// `"Những bài hát mới và thịnh hành"` (New & Trending Songs).
pub async fn youtube_music_shelf(http: &reqwest::Client, locale: Locale) -> Result<Vec<Shelf>> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": YT_WEB_VERSION,
                "hl": locale.hl,
                "gl": locale.gl,
            }
        },
        "browseId": YT_MUSIC_CHANNEL,
    });
    let resp: Value = http
        .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("User-Agent", YT_UA)
        .header("Cookie", "SOCS=CAISAiAD")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(parse_youtube_music_featured_shelves(&resp))
}

fn parse_yt_lockup(lm: &Value, cid: &str, ctype: &str) -> Option<Card> {
    let title = lm["metadata"]["lockupMetadataViewModel"]["title"]["content"].as_str()?.trim().to_owned();
    if title.is_empty() {
        return None;
    }

    let img = &lm["contentImage"];
    let sources = img["thumbnailViewModel"]["image"]["sources"]
        .as_array()
        .or_else(|| img["collectionThumbnailViewModel"]["primaryThumbnail"]["thumbnailViewModel"]["image"]["sources"].as_array())?;
    let thumbs: Vec<Thumb> = sources
        .iter()
        .filter_map(|s| {
            Some(Thumb {
                url: s["url"].as_str()?.to_owned(),
                width: s["width"].as_u64().unwrap_or(0) as u32,
                height: s["height"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect();

    let mut meta_parts: Vec<String> = Vec::new();
    let mut badge_text: Option<String> = None;
    let overlays = img["thumbnailViewModel"]["overlays"]
        .as_array()
        .or_else(|| img["collectionThumbnailViewModel"]["primaryThumbnail"]["thumbnailViewModel"]["overlays"].as_array());
    if let Some(overlays) = overlays {
        for ov in overlays {
            if let Some(txt) = ov["thumbnailOverlayBadgeViewModel"]["thumbnailBadges"][0]["thumbnailBadgeViewModel"]["text"].as_str() {
                let t = txt.trim();
                if !t.is_empty() {
                    badge_text = Some(t.to_owned());
                }
            }
        }
    }
    let mut first_artist: Option<Link> = None;
    if let Some(rows) = lm["metadata"]["lockupMetadataViewModel"]["metadata"]["contentMetadataViewModel"]["metadataRows"].as_array() {
        for row in rows {
            if let Some(parts) = row["metadataParts"].as_array() {
                for p in parts {
                    if let Some(raw_txt) = p["text"]["content"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        let lower = raw_txt.to_lowercase();
                        if lower.contains("xem toàn bộ danh sách") || lower.contains("view full playlist") || lower.contains("cập nhật") || lower.contains("updated") {
                            continue;
                        }
                        let txt = raw_txt
                            .replace("YouTube Music", "Muziz")
                            .replace("Youtube Music", "Muziz")
                            .replace("YOUTUBE MUSIC", "MUZIZ");
                        if first_artist.is_none() {
                            let artist_id = p["text"]["commandRuns"][0]["onTap"]["innertubeCommand"]["browseEndpoint"]["browseId"].as_str().map(str::to_owned);
                            first_artist = Some(Link { name: txt.clone(), id: artist_id });
                        }
                        if !meta_parts.iter().any(|existing| existing.eq_ignore_ascii_case(&txt)) {
                            meta_parts.push(txt);
                        }
                    }
                }
            }
        }
    }

    let is_video = ctype == "LOCKUP_CONTENT_TYPE_VIDEO";
    let is_landscape = thumbs.iter().any(|t| t.height > 0 && t.width * 4 > t.height * 5);
    if !is_video
        && let Some(badge) = &badge_text
        && !meta_parts.iter().any(|p| p == badge)
    {
        meta_parts.push(badge.clone());
    }
    let subtitle = if meta_parts.is_empty() {
        if is_video { crate::tr!("nav-videos").to_owned() } else { crate::tr!("nav-playlists").to_owned() }
    } else {
        meta_parts.join(" • ")
    };

    if is_video {
        let artists = first_artist.into_iter().collect();
        let duration = badge_text.as_deref().and_then(parse_mmss);
        let track = Track {
            id: cid.to_owned(),
            title: title.clone(),
            artists,
            album: None,
            duration,
            thumbs: thumbs.clone(),
            track_nr: None,
            plays: None,
            music_video: false,
            video: true,
            explicit: false,
            stands_for: None,
        };
        Some(Card { title, subtitle, thumbs, target: Target::Song(track), round: false, links: Vec::new(), album: None, wide: true })
    } else {
        Some(Card {
            title,
            subtitle,
            thumbs,
            target: Target::Playlist(cid.to_owned()),
            round: false,
            links: Vec::new(),
            album: None,
            wide: is_landscape,
        })
    }
}

/// Parse a YouTube Web `videoRenderer` JSON object into a playable [`Track`].
fn parse_yt_video_renderer(v: &Value) -> Option<Track> {
    let id = v["videoId"].as_str().filter(|s| !s.is_empty())?;
    let title = yt_runs_text(&v["title"])?;
    let channel = yt_runs_text(&v["ownerText"]).or_else(|| yt_runs_text(&v["longBylineText"]));
    let channel_id = v["ownerText"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"]
        .as_str()
        .or_else(|| v["longBylineText"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let artists = channel.map(|name| vec![Link { name, id: channel_id }]).unwrap_or_default();
    let duration = v["lengthText"]["simpleText"].as_str().and_then(parse_mmss);
    let thumbs: Vec<Thumb> = v["thumbnail"]["thumbnails"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|t| {
            Some(Thumb {
                url: t["url"].as_str()?.to_owned(),
                width: t["width"].as_u64().unwrap_or(0) as u32,
                height: t["height"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect();
    Some(Track {
        id: id.to_owned(),
        title,
        artists,
        album: None,
        duration,
        thumbs,
        track_nr: None,
        plays: None,
        music_video: false,
        video: true,
        explicit: false,
        stands_for: None,
    })
}

fn collect_yt_search_items(items: &[Value], out: &mut Vec<Track>, seen: &mut HashSet<String>, limit: usize) {
    for item in items {
        if out.len() >= limit {
            return;
        }
        if let Some(t) = parse_yt_video_renderer(&item["videoRenderer"]) {
            if seen.insert(t.id.clone()) {
                out.push(t);
            }
            continue;
        }
        for nested in [
            item["shelfRenderer"]["content"]["verticalListRenderer"]["items"].as_array(),
            item["shelfRenderer"]["content"]["horizontalListRenderer"]["items"].as_array(),
            item["gridRenderer"]["items"].as_array(),
        ]
        .into_iter()
        .flatten()
        {
            for sub in nested {
                if out.len() >= limit {
                    return;
                }
                if let Some(t) = parse_yt_video_renderer(&sub["videoRenderer"])
                    && seen.insert(t.id.clone())
                {
                    out.push(t);
                }
            }
        }
    }
}

fn parse_youtube_search_page(resp: &Value, limit: usize) -> crate::ytm::SearchPage {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut continuation = None;

    let mut visit_sections = |sections: &[Value]| {
        for sec in sections {
            if let Some(items) = sec["itemSectionRenderer"]["contents"].as_array() {
                collect_yt_search_items(items, &mut out, &mut seen, limit);
            }
            if continuation.is_none() {
                continuation = sec["continuationItemRenderer"]["continuationEndpoint"]["continuationCommand"]["token"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
        }
    };

    if let Some(sections) = resp["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]["sectionListRenderer"]["contents"].as_array() {
        visit_sections(sections);
    }
    if let Some(cmds) = resp["onResponseReceivedCommands"].as_array() {
        for cmd in cmds {
            if let Some(items) = cmd["appendContinuationItemsAction"]["continuationItems"].as_array() {
                visit_sections(items);
            }
        }
    }

    crate::ytm::SearchPage { tracks: out, continuation }
}

/// Search ALL videos on `www.youtube.com/youtubei/v1/search` (music and non-music alike:
/// vlogs, podcasts, tutorials, gaming, reviews, live shows, documentaries, etc.) with pagination.
pub async fn youtube_search_page(http: &reqwest::Client, query: &str, locale: Locale) -> Result<crate::ytm::SearchPage> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": YT_WEB_VERSION,
                "hl": locale.hl,
                "gl": locale.gl,
            }
        },
        "query": query,
        "params": "EgIQAQ==",
    });
    let resp: Value = http
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("User-Agent", YT_UA)
        .header("Cookie", "SOCS=CAISAiAD")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_youtube_search_page(&resp, 40))
}

/// Load the next page of ALL YouTube videos using a continuation token from [`youtube_search_page`].
pub async fn youtube_search_more(http: &reqwest::Client, token: &str, locale: Locale) -> Result<crate::ytm::SearchPage> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": YT_WEB_VERSION,
                "hl": locale.hl,
                "gl": locale.gl,
            }
        },
        "continuation": token,
    });
    let resp: Value = http
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("User-Agent", YT_UA)
        .header("Cookie", "SOCS=CAISAiAD")
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_youtube_search_page(&resp, 40))
}

/// Search `www.youtube.com/youtubei/v1/search` for all YouTube videos matching `query`.
pub async fn youtube_search(http: &reqwest::Client, query: &str, locale: Locale) -> Result<Vec<Track>> {
    Ok(youtube_search_page(http, query, locale).await?.tracks)
}

fn yt_runs_text(v: &Value) -> Option<String> {
    if let Some(s) = v["simpleText"].as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_owned());
        }
    }
    let s: String = v["runs"].as_array()?.iter().filter_map(|r| r["text"].as_str()).collect();
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

// ------------------------------------------------------------------ Apple Music

fn chart_collection(id: String, title: String, subtitle: String, tracks: Vec<Track>) -> Collection {
    let thumbs = tracks.first().map(|t| t.thumbs.clone()).unwrap_or_default();
    let count = tracks.len() as u64;
    let set_ids = vec![None; tracks.len()];
    Collection {
        id,
        is_album: false,
        save_id: None,
        mix: None,
        title,
        subtitle,
        artists: Vec::new(),
        description: None,
        thumbs,
        tracks,
        set_ids,
        count: Some(count),
        owned: false,
        sorts: Vec::new(),
    }
}

/// Top 100 Songs + Top 50 Albums shelves from Apple Music's public RSS feed (`VN` when `gl == "VN"`, else `US`).
async fn fetch_apple_music_home(http: &reqwest::Client, locale: Locale) -> Result<(Vec<Shelf>, Option<Collection>)> {
    let cc = if locale.gl.eq_ignore_ascii_case("VN") { "vn" } else { "us" };
    let songs_url = format!("https://rss.marketingtools.apple.com/api/v2/{cc}/music/most-played/100/songs.json");
    let albums_url = format!("https://rss.marketingtools.apple.com/api/v2/{cc}/music/most-played/50/albums.json");

    let songs_fut = async {
        http.get(&songs_url)
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let albums_fut = async {
        http.get(&albums_url)
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let (songs_res, albums_res) = tokio::join!(songs_fut, albums_fut);

    let mut shelves = Vec::new();
    let mut full_chart = None;

    if let Ok(resp) = songs_res {
        let all_cards = parse_apple_music_chart(&resp);
        if !all_cards.is_empty() {
            let chart_id = format!("am_chart:{cc}");
            let full_tracks: Vec<Track> = all_cards
                .iter()
                .filter_map(|c| match &c.target {
                    Target::Song(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            full_chart = Some(chart_collection(
                chart_id.clone(),
                crate::tr!("nav-apple-music-charts").to_owned(),
                "Top 100".to_owned(),
                full_tracks,
            ));
            let home_cards: Vec<Card> = all_cards.into_iter().take(50).collect();
            shelves.push(Shelf {
                title: crate::tr!("nav-apple-music-charts").to_owned(),
                strapline: Some("MUZIZ CHARTS".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more: Some(ShelfMore {
                    label: crate::tr!("nav-see-more").to_owned(),
                    action: ShelfAction::Open(Target::Playlist(chart_id)),
                }),
                kind: ShelfKind::Cards(home_cards),
            });
        }
    }

    if let Ok(resp) = albums_res {
        let albums = parse_apple_music_albums(&resp, cc);
        if !albums.is_empty() {
            let more = albums.first().map(|c| ShelfMore {
                label: crate::tr!("nav-see-more").to_owned(),
                action: ShelfAction::Open(c.target.clone()),
            });
            shelves.push(Shelf {
                title: crate::tr!("nav-apple-music-albums").to_owned(),
                strapline: Some("MUZIZ SELECT".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more,
                kind: ShelfKind::Cards(albums),
            });
        }
    }

    if shelves.is_empty() {
        anyhow::bail!("Apple Music returned no home shelves");
    }
    Ok((shelves, full_chart))
}

fn parse_apple_music_albums(resp: &Value, cc: &str) -> Vec<Card> {
    let items = resp["feed"]["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item["id"].as_str().filter(|s| !s.is_empty()) else { continue };
        let Some(title) = item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = item["artistName"].as_str().map(str::trim).unwrap_or_default();
        let thumbs = item["artworkUrl100"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(|u| {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                vec![Thumb { url: hd, width: 500, height: 500 }]
            })
            .unwrap_or_default();
        let subtitle = if artist_str.is_empty() {
            crate::tr!("ui-album").to_owned()
        } else {
            artist_str.to_owned()
        };
        cards.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Album(format!("am_al:{id}:{cc}")),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    cards
}

/// Fetch full tracklist of an Apple Music album via iTunes public Lookup API.
async fn fetch_apple_music_album(http: &reqwest::Client, album_id: &str, cc: &str) -> Result<Collection> {
    let resp: Value = http
        .get("https://itunes.apple.com/lookup")
        .query(&[("id", album_id), ("entity", "song"), ("country", cc)])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let items = resp["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut title = String::new();
    let mut artist_str = String::new();
    let mut thumbs: Vec<Thumb> = Vec::new();
    let mut tracks: Vec<Track> = Vec::new();

    for item in items {
        let wtype = item["wrapperType"].as_str().unwrap_or_default();
        if wtype == "collection" {
            if let Some(name) = item["collectionName"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                title = name.to_owned();
            }
            if let Some(a) = item["artistName"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                artist_str = a.to_owned();
            }
            if let Some(u) = item["artworkUrl100"].as_str().filter(|u| !u.is_empty()) {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                thumbs = vec![Thumb { url: hd, width: 500, height: 500 }];
            }
            continue;
        }
        if wtype != "track" {
            continue;
        }
        let Some(tid) = item["trackId"].as_u64().map(|n| n.to_string()).or_else(|| item["trackId"].as_str().map(str::to_owned)) else {
            continue;
        };
        let Some(tname) = item["trackName"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let tartist = item["artistName"].as_str().map(str::trim).unwrap_or(artist_str.as_str());
        let duration = item["trackTimeMillis"].as_u64().filter(|&ms| ms >= 1000).map(|ms| (ms / 1000) as u32);
        let explicit = item["trackExplicitness"].as_str().is_some_and(|e| e.eq_ignore_ascii_case("explicit"));
        let t_thumbs = item["artworkUrl100"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(|u| {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                vec![Thumb { url: hd, width: 500, height: 500 }]
            })
            .unwrap_or_else(|| thumbs.clone());
        tracks.push(Track {
            id: format!("am:{tid}"),
            title: tname.to_owned(),
            artists: split_artist_links(tartist),
            album: (!title.is_empty()).then(|| Link { name: title.clone(), id: None }),
            duration,
            thumbs: t_thumbs,
            track_nr: item["trackNumber"].as_u64().map(|n| n as u16),
            plays: None,
            music_video: false,
            video: false,
            explicit,
            stands_for: None,
        });
    }
    if tracks.is_empty() {
        anyhow::bail!("Apple Music album {album_id} has no tracks");
    }
    if title.is_empty() {
        title = crate::tr!("ui-album").to_owned();
    }
    let count = tracks.len() as u64;
    let set_ids = vec![None; tracks.len()];
    Ok(Collection {
        id: format!("am_al:{album_id}:{cc}"),
        is_album: true,
        save_id: None,
        mix: None,
        title,
        subtitle: if artist_str.is_empty() { crate::tr!("ui-album").to_owned() } else { artist_str.clone() },
        artists: split_artist_links(&artist_str),
        description: None,
        thumbs,
        tracks,
        set_ids,
        count: Some(count),
        owned: false,
        sorts: Vec::new(),
    })
}

fn parse_apple_music_chart(resp: &Value) -> Vec<Card> {
    let items = resp["feed"]["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item["id"].as_str().filter(|s| !s.is_empty()) else { continue };
        let Some(title) = item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = item["artistName"].as_str().map(str::trim).unwrap_or_default();
        let artists = split_artist_links(artist_str);
        let thumbs = item["artworkUrl100"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(|u| {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                vec![Thumb { url: hd, width: 500, height: 500 }]
            })
            .unwrap_or_default();
        let explicit = item["contentAdvisoryRating"].as_str().is_some_and(|r| r.eq_ignore_ascii_case("Explict") || r.eq_ignore_ascii_case("Explicit"));
        let track = Track {
            id: format!("am:{id}"),
            title: title.to_owned(),
            artists,
            album: None,
            duration: None,
            thumbs: thumbs.clone(),
            track_nr: None,
            plays: None,
            music_video: false,
            video: false,
            explicit,
            stands_for: None,
        };
        let subtitle = if artist_str.is_empty() { crate::tr!("ui-song").to_owned() } else { artist_str.to_owned() };
        cards.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Song(track),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    cards
}

/// Search Apple Music's public iTunes catalog (`vn` when `gl == "VN"`, else `us`).
pub async fn apple_music_search(http: &reqwest::Client, query: &str, locale: Locale) -> Result<Vec<Track>> {
    let cc = if locale.gl.eq_ignore_ascii_case("VN") { "vn" } else { "us" };
    let resp: Value = http
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", query),
            ("media", "music"),
            ("entity", "song"),
            ("limit", "40"),
            ("country", cc),
        ])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_apple_music_search(&resp))
}

/// Search Apple Music's public iTunes album catalog (`vn` when `gl == "VN"`, else `us`).
pub async fn apple_music_album_search(http: &reqwest::Client, query: &str, locale: Locale) -> Result<Vec<Card>> {
    let cc = if locale.gl.eq_ignore_ascii_case("VN") { "vn" } else { "us" };
    let resp: Value = http
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", query),
            ("media", "music"),
            ("entity", "album"),
            ("limit", "12"),
            ("country", cc),
        ])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let items = resp["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item["collectionId"].as_u64().map(|n| n.to_string()) else { continue };
        let Some(title) = item["collectionName"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = item["artistName"].as_str().map(str::trim).unwrap_or_default();
        let thumbs = item["artworkUrl100"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(|u| {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                vec![Thumb { url: hd, width: 500, height: 500 }]
            })
            .unwrap_or_default();
        let subtitle = if artist_str.is_empty() {
            crate::tr!("ui-album").to_owned()
        } else {
            artist_str.to_owned()
        };
        out.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Album(format!("am_al:{id}:{cc}")),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    Ok(out)
}

fn parse_apple_music_search(resp: &Value) -> Vec<Track> {
    let items = resp["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let id = match item["trackId"].as_u64() {
            Some(n) => n.to_string(),
            None => match item["trackId"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.to_owned(),
                None => continue,
            },
        };
        let Some(title) = item["trackName"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = item["artistName"].as_str().map(str::trim).unwrap_or_default();
        let artists = split_artist_links(artist_str);
        let album = item["collectionName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| Link { name: name.to_owned(), id: None });
        let duration = item["trackTimeMillis"].as_u64().filter(|&ms| ms >= 1000).map(|ms| (ms / 1000) as u32);
        let explicit = item["trackExplicitness"].as_str().is_some_and(|e| e.eq_ignore_ascii_case("explicit"));
        let thumbs = item["artworkUrl100"]
            .as_str()
            .filter(|u| !u.is_empty())
            .map(|u| {
                let hd = u.replace("100x100bb", "500x500bb").replace("100x100", "500x500");
                vec![Thumb { url: hd, width: 500, height: 500 }]
            })
            .unwrap_or_default();
        out.push(Track {
            id: format!("am:{id}"),
            title: title.to_owned(),
            artists,
            album,
            duration,
            thumbs,
            track_nr: item["trackNumber"].as_u64().map(|n| n as u16),
            plays: None,
            music_video: false,
            video: false,
            explicit,
            stands_for: None,
        });
    }
    out
}

// ------------------------------------------------------------------ Deezer

/// Global Top 100 Tracks + 30 Featured Editorial Playlists from Deezer's public API.
async fn fetch_deezer_home(http: &reqwest::Client) -> Result<(Vec<Shelf>, Option<Collection>)> {
    let tracks_fut = async {
        http.get("https://api.deezer.com/chart/0/tracks?limit=100")
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let playlists_fut = async {
        http.get("https://api.deezer.com/chart/0/playlists?limit=30")
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let (tracks_res, playlists_res) = tokio::join!(tracks_fut, playlists_fut);

    let mut shelves = Vec::new();
    let mut full_chart = None;

    if let Ok(resp) = tracks_res {
        let all_cards = parse_deezer_chart(&resp);
        if !all_cards.is_empty() {
            let chart_id = "dz_chart:0".to_owned();
            let full_tracks: Vec<Track> = all_cards
                .iter()
                .filter_map(|c| match &c.target {
                    Target::Song(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            full_chart = Some(chart_collection(
                chart_id.clone(),
                crate::tr!("nav-deezer-charts").to_owned(),
                "Top 100".to_owned(),
                full_tracks,
            ));
            let home_cards: Vec<Card> = all_cards.into_iter().take(50).collect();
            shelves.push(Shelf {
                title: crate::tr!("nav-deezer-charts").to_owned(),
                strapline: Some("GLOBAL".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more: Some(ShelfMore {
                    label: crate::tr!("nav-see-more").to_owned(),
                    action: ShelfAction::Open(Target::Playlist(chart_id)),
                }),
                kind: ShelfKind::Cards(home_cards),
            });
        }
    }

    if let Ok(resp) = playlists_res {
        let playlists = parse_deezer_playlists(&resp);
        if !playlists.is_empty() {
            let more = playlists.first().map(|c| ShelfMore {
                label: crate::tr!("nav-see-more").to_owned(),
                action: ShelfAction::Open(c.target.clone()),
            });
            shelves.push(Shelf {
                title: crate::tr!("nav-deezer-playlists").to_owned(),
                strapline: Some("MUZIZ SELECT".to_owned()),
                strap_thumb: None,
                own: false,
                speed_dial: false,
                more,
                kind: ShelfKind::Cards(playlists),
            });
        }
    }

    if shelves.is_empty() {
        anyhow::bail!("Deezer returned no home shelves");
    }
    Ok((shelves, full_chart))
}

fn parse_deezer_playlists(resp: &Value) -> Vec<Card> {
    let items = resp["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::with_capacity(items.len());
    for item in items {
        let id = match item["id"].as_u64() {
            Some(n) => n.to_string(),
            None => match item["id"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.to_owned(),
                None => continue,
            },
        };
        let Some(title) = item["title"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let nb = item["nb_tracks"].as_u64().unwrap_or(0);
        let subtitle = if nb > 0 {
            crate::tr!("status-songs", count = nb)
        } else {
            crate::tr!("transfer-playlist").to_owned()
        };
        let cover_url = item["picture_big"]
            .as_str()
            .or_else(|| item["picture_xl"].as_str())
            .or_else(|| item["picture_medium"].as_str())
            .filter(|u| !u.is_empty());
        let thumbs = cover_url.map(|u| vec![Thumb { url: u.to_owned(), width: 500, height: 500 }]).unwrap_or_default();
        cards.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Playlist(format!("dz_pl:{id}")),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    cards
}

/// Fetch full tracklist of a Deezer playlist (up to 200+ tracks).
async fn fetch_deezer_playlist(http: &reqwest::Client, playlist_id: &str) -> Result<Collection> {
    let url = format!("https://api.deezer.com/playlist/{playlist_id}");
    let resp: Value = http
        .get(&url)
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let title = resp["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(crate::tr!("transfer-playlist")).to_owned();
    let cover_url = resp["picture_big"]
        .as_str()
        .or_else(|| resp["picture_xl"].as_str())
        .or_else(|| resp["picture_medium"].as_str())
        .filter(|u| !u.is_empty());
    let thumbs = cover_url.map(|u| vec![Thumb { url: u.to_owned(), width: 500, height: 500 }]).unwrap_or_default();
    let tracks_val = json!({ "data": resp["tracks"]["data"].clone() });
    let tracks: Vec<Track> = parse_deezer_chart(&tracks_val)
        .into_iter()
        .filter_map(|c| match c.target {
            Target::Song(t) => Some(t),
            _ => None,
        })
        .collect();
    if tracks.is_empty() {
        anyhow::bail!("Deezer playlist {playlist_id} has no tracks");
    }
    let count = tracks.len() as u64;
    let set_ids = vec![None; tracks.len()];
    Ok(Collection {
        id: format!("dz_pl:{playlist_id}"),
        is_album: false,
        save_id: None,
        mix: None,
        title,
        subtitle: crate::tr!("transfer-playlist").to_owned(),
        artists: Vec::new(),
        description: resp["description"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
        thumbs,
        tracks,
        set_ids,
        count: Some(count),
        owned: false,
        sorts: Vec::new(),
    })
}

fn parse_deezer_chart(resp: &Value) -> Vec<Card> {
    let items = resp["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::with_capacity(items.len());
    for item in items {
        let id = match item["id"].as_u64() {
            Some(n) => n.to_string(),
            None => match item["id"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.to_owned(),
                None => continue,
            },
        };
        let Some(title) = item["title_short"]
            .as_str()
            .or_else(|| item["title"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let artist_str = item["artist"]["name"].as_str().map(str::trim).unwrap_or_default();
        let artists = split_artist_links(artist_str);
        let duration = item["duration"].as_u64().filter(|&d| d > 0).map(|d| d as u32);
        let explicit = item["explicit_lyrics"].as_bool().unwrap_or(false);
        let album_title = item["album"]["title"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let cover_url = item["album"]["cover_big"]
            .as_str()
            .or_else(|| item["album"]["cover_xl"].as_str())
            .or_else(|| item["album"]["cover_medium"].as_str())
            .filter(|u| !u.is_empty());
        let thumbs = cover_url.map(|u| vec![Thumb { url: u.to_owned(), width: 500, height: 500 }]).unwrap_or_default();
        let track = Track {
            id: format!("dz:{id}"),
            title: title.to_owned(),
            artists,
            album: album_title.map(|n| Link { name: n.to_owned(), id: None }),
            duration,
            thumbs: thumbs.clone(),
            track_nr: None,
            plays: None,
            music_video: false,
            video: false,
            explicit,
            stands_for: None,
        };
        let subtitle = if artist_str.is_empty() { crate::tr!("ui-song").to_owned() } else { artist_str.to_owned() };
        cards.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Song(track),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    cards
}

/// Search Deezer's public track catalog.
pub async fn deezer_search(http: &reqwest::Client, query: &str) -> Result<Vec<Track>> {
    let resp: Value = http
        .get("https://api.deezer.com/search/track")
        .query(&[("q", query), ("limit", "40")])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_deezer_chart(&resp)
        .into_iter()
        .filter_map(|c| match c.target {
            Target::Song(t) => Some(t),
            _ => None,
        })
        .collect())
}

/// Search Deezer's public playlist catalog.
pub async fn deezer_playlist_search(http: &reqwest::Client, query: &str) -> Result<Vec<Card>> {
    let resp: Value = http
        .get("https://api.deezer.com/search/playlist")
        .query(&[("q", query), ("limit", "12")])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_deezer_playlists(&resp))
}

// ------------------------------------------------------------------ SoundCloud

async fn discover_soundcloud_client_id(http: &reqwest::Client) -> Result<String> {
    let html = http
        .get("https://soundcloud.com/discover")
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let mut js_urls: Vec<String> = Vec::new();
    let mut rest = html.as_str();
    while let Some(idx) = rest.find("https://a-v2.sndcdn.com/assets/") {
        let tail = &rest[idx..];
        if let Some(end) = tail.find(".js") {
            let candidate = &tail[..end + 3];
            if candidate.len() < 160 && !candidate.contains('"') && !candidate.contains('\'') && !js_urls.iter().any(|u| u == candidate) {
                js_urls.push(candidate.to_owned());
            }
            rest = &tail[end + 3..];
        } else {
            break;
        }
    }

    // SoundCloud's public web `client_id` lives in one of the last bundles on `/discover`.
    for url in js_urls.into_iter().rev().take(8) {
        let Ok(resp) = http.get(&url).header("User-Agent", YT_UA).send().await else { continue };
        let Ok(resp) = resp.error_for_status() else { continue };
        let Ok(js) = resp.text().await else { continue };
        if let Some(cid) = extract_soundcloud_client_id(&js) {
            return Ok(cid);
        }
    }
    anyhow::bail!("could not discover SoundCloud public client_id")
}

fn extract_soundcloud_client_id(js: &str) -> Option<String> {
    for needle in ["client_id:\"", "client_id:'", "client_id=\""] {
        let quote = needle.as_bytes()[needle.len() - 1] as char;
        let mut rest = js;
        while let Some(idx) = rest.find(needle) {
            let after = &rest[idx + needle.len()..];
            if let Some(end) = after.find(quote) {
                let candidate = &after[..end];
                if (20..=48).contains(&candidate.len()) && candidate.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Some(candidate.to_owned());
                }
            }
            rest = after;
        }
    }
    None
}

async fn fetch_soundcloud_trending(http: &reqwest::Client, client_id: &str) -> Result<(Vec<Shelf>, Option<Collection>)> {
    let trend_fut = async {
        http.get("https://api-v2.soundcloud.com/charts")
            .query(&[
                ("kind", "trending"),
                ("genre", "soundcloud:genres:all-music"),
                ("limit", "50"),
                ("client_id", client_id),
            ])
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let top_fut = async {
        http.get("https://api-v2.soundcloud.com/charts")
            .query(&[
                ("kind", "top"),
                ("genre", "soundcloud:genres:all-music"),
                ("limit", "50"),
                ("client_id", client_id),
            ])
            .header("User-Agent", YT_UA)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
    };
    let (trend_res, top_res) = tokio::join!(trend_fut, top_fut);

    let mut all_cards: Vec<Card> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut any_ok = false;

    for res in [trend_res, top_res] {
        if let Ok(resp) = res {
            any_ok = true;
            for c in parse_soundcloud_chart(&resp) {
                if let Target::Song(ref t) = c.target
                    && seen_ids.insert(t.id.clone())
                {
                    all_cards.push(c);
                }
            }
        }
    }
    if !any_ok {
        anyhow::bail!("SoundCloud charts request failed");
    }
    if all_cards.is_empty() {
        return Ok((Vec::new(), None));
    }

    let chart_id = "sc_chart:trending".to_owned();
    let full_tracks: Vec<Track> = all_cards
        .iter()
        .filter_map(|c| match &c.target {
            Target::Song(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    let full_chart = chart_collection(
        chart_id.clone(),
        crate::tr!("nav-soundcloud-charts").to_owned(),
        "Trending & Top 50".to_owned(),
        full_tracks,
    );
    let home_cards: Vec<Card> = all_cards.into_iter().take(50).collect();
    Ok((
        vec![Shelf {
            title: crate::tr!("nav-soundcloud-charts").to_owned(),
            strapline: Some("UNDERGROUND".to_owned()),
            strap_thumb: None,
            own: false,
            speed_dial: false,
            more: Some(ShelfMore {
                label: crate::tr!("nav-see-more").to_owned(),
                action: ShelfAction::Open(Target::Playlist(chart_id)),
            }),
            kind: ShelfKind::Cards(home_cards),
        }],
        Some(full_chart),
    ))
}

fn parse_soundcloud_chart(resp: &Value) -> Vec<Card> {
    let items = resp["collection"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::with_capacity(items.len());
    for entry in items {
        let t = &entry["track"];
        let id = match t["id"].as_u64() {
            Some(n) => n.to_string(),
            None => match t["id"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.to_owned(),
                None => continue,
            },
        };
        let Some(title) = t["title"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = t["user"]["username"]
            .as_str()
            .or_else(|| t["publisher_metadata"]["artist"].as_str())
            .map(str::trim)
            .unwrap_or_default();
        let artists = if artist_str.is_empty() {
            Vec::new()
        } else {
            vec![Link { name: artist_str.to_owned(), id: None }]
        };
        let duration = t["duration"].as_u64().filter(|&ms| ms >= 1000).map(|ms| (ms / 1000) as u32);
        let plays = t["playback_count"].as_u64();
        let art_url = t["artwork_url"]
            .as_str()
            .filter(|u| !u.is_empty())
            .or_else(|| t["user"]["avatar_url"].as_str().filter(|u| !u.is_empty()))
            .map(|u| u.replace("-large.", "-t500x500."));
        let thumbs = art_url.map(|url| vec![Thumb { url, width: 500, height: 500 }]).unwrap_or_default();
        let track = Track {
            id: format!("sc:{id}"),
            title: title.to_owned(),
            artists,
            album: None,
            duration,
            thumbs: thumbs.clone(),
            track_nr: None,
            plays,
            music_video: false,
            video: false,
            explicit: false,
            stands_for: None,
        };
        let subtitle = if artist_str.is_empty() { crate::tr!("ui-song").to_owned() } else { artist_str.to_owned() };
        cards.push(Card {
            title: title.to_owned(),
            subtitle,
            thumbs,
            target: Target::Song(track),
            round: false,
            links: Vec::new(),
            album: None,
            wide: false,
        });
    }
    cards
}

async fn fetch_soundcloud_search(http: &reqwest::Client, query: &str, client_id: &str) -> Result<Vec<Track>> {
    let resp: Value = http
        .get("https://api-v2.soundcloud.com/search/tracks")
        .query(&[("q", query), ("limit", "40"), ("client_id", client_id)])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_soundcloud_search(&resp))
}

fn parse_soundcloud_search(resp: &Value) -> Vec<Track> {
    let items = resp["collection"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::with_capacity(items.len());
    for t in items {
        let id = match t["id"].as_u64() {
            Some(n) => n.to_string(),
            None => match t["id"].as_str().filter(|s| !s.is_empty()) {
                Some(s) => s.to_owned(),
                None => continue,
            },
        };
        let Some(title) = t["title"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let artist_str = t["user"]["username"]
            .as_str()
            .or_else(|| t["publisher_metadata"]["artist"].as_str())
            .map(str::trim)
            .unwrap_or_default();
        let artists = if artist_str.is_empty() {
            Vec::new()
        } else {
            vec![Link { name: artist_str.to_owned(), id: None }]
        };
        let duration = t["duration"].as_u64().filter(|&ms| ms >= 1000).map(|ms| (ms / 1000) as u32);
        let plays = t["playback_count"].as_u64();
        let art_url = t["artwork_url"]
            .as_str()
            .filter(|u| !u.is_empty())
            .or_else(|| t["user"]["avatar_url"].as_str().filter(|u| !u.is_empty()))
            .map(|u| u.replace("-large.", "-t500x500."));
        let thumbs = art_url.map(|url| vec![Thumb { url, width: 500, height: 500 }]).unwrap_or_default();
        out.push(Track {
            id: format!("sc:{id}"),
            title: title.to_owned(),
            artists,
            album: None,
            duration,
            thumbs,
            track_nr: None,
            plays,
            music_video: false,
            video: false,
            explicit: false,
            stands_for: None,
        });
    }
    out
}

// ------------------------------------------------------------------ Zing MP3

/// Real-time Top 100 `#zingchart` shelf from Zing MP3.
async fn fetch_zing_home(http: &reqwest::Client) -> Result<(Vec<Shelf>, Option<Collection>)> {
    let resp: Value = http
        .get("https://mp3.zing.vn/xhr/chart-realtime?songId=0&time=-1&count=100&chart=song")
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let songs = resp["data"]["song"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut tracks = Vec::with_capacity(songs.len());
    for s in songs {
        let Some(sid) = s["id"].as_str().filter(|x| !x.is_empty()) else { continue };
        let Some(title) = s["title"].as_str().or_else(|| s["name"].as_str()).map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let code = s["code"].as_str().unwrap_or_default();
        let artist_str = s["artists_names"].as_str().or_else(|| s["performer"].as_str()).unwrap_or_default();
        let artists = split_artist_links(artist_str);
        let duration = s["duration"].as_u64().map(|d| d as u32);
        let thumb_url = s["thumbnail"].as_str().filter(|u| !u.is_empty()).map(normalize_zing_thumb);
        let thumbs = thumb_url.map(|url| vec![Thumb { url, width: 240, height: 240 }]).unwrap_or_default();
        let plays = s["total"].as_u64();
        let album = s["album"]["title"]
            .as_str()
            .filter(|a| !a.is_empty())
            .map(|name| Link { name: name.to_owned(), id: None });
        tracks.push(Track {
            id: format!("zg:{sid}:{code}"),
            title: title.to_owned(),
            artists,
            album,
            duration,
            thumbs,
            track_nr: None,
            plays,
            music_video: false,
            video: false,
            explicit: false,
            stands_for: None,
        });
    }
    if tracks.is_empty() {
        return Ok((Vec::new(), None));
    }
    let chart_id = "zg_chart:vn".to_owned();
    let full_chart = chart_collection(
        chart_id.clone(),
        crate::tr!("nav-zing-chart").to_owned(),
        "Top 100".to_owned(),
        tracks.clone(),
    );
    let home_tracks: Vec<Track> = tracks.into_iter().take(48).collect();
    Ok((
        vec![Shelf {
            title: crate::tr!("nav-zing-chart").to_owned(),
            strapline: Some("V-POP".to_owned()),
            strap_thumb: None,
            own: false,
            speed_dial: false,
            more: Some(ShelfMore {
                label: crate::tr!("nav-see-more").to_owned(),
                action: ShelfAction::Open(Target::Playlist(chart_id)),
            }),
            kind: ShelfKind::Songs { tracks: home_tracks, rows: 4 },
        }],
        Some(full_chart),
    ))
}

pub async fn zing_search(http: &reqwest::Client, query: &str) -> Result<Vec<Track>> {
    let resp: Value = http
        .get("https://ac.zingmp3.vn/complete")
        .query(&[("type", "artist,song,key,code"), ("num", "40"), ("query", query)])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let songs = resp["data"][0]["song"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::with_capacity(songs.len());
    for s in songs {
        let Some(sid) = s["id"].as_str().filter(|x| !x.is_empty()) else { continue };
        let Some(title) = s["name"].as_str().map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let artist_str = s["artist"].as_str().unwrap_or_default();
        let duration = s["duration"].as_str().and_then(|d| d.parse::<u32>().ok()).or_else(|| s["duration"].as_u64().map(|d| d as u32));
        let thumbs = s["thumb"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(|t| {
                let url = if t.starts_with("http") { t.to_owned() } else { format!("https://photo-resize-zmp3.zmdcdn.me/w480_r1x1_jpeg/{}", t.trim_start_matches('/')) };
                vec![Thumb { url, width: 480, height: 480 }]
            })
            .unwrap_or_default();
        out.push(Track {
            id: format!("zg:{sid}:"),
            title: title.to_owned(),
            artists: split_artist_links(artist_str),
            album: None,
            duration,
            thumbs,
            track_nr: None,
            plays: None,
            music_video: false,
            video: false,
            explicit: false,
            stands_for: None,
        });
    }
    Ok(out)
}

/// Fetch direct Zing MP3 audio stream URL (`128` or `320`) by Zing stream `code` (used when no YouTube match exists).
pub async fn zing_stream_url(http: &reqwest::Client, code: &str) -> Result<String> {
    if code.is_empty() {
        anyhow::bail!("missing Zing MP3 stream code");
    }
    let resp: Value = http
        .get("https://mp3.zing.vn/xhr/media/get-source")
        .query(&[("type", "audio"), ("key", code)])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let src = &resp["data"]["source"];
    let url = src["320"]
        .as_str()
        .filter(|u| !u.is_empty() && !u.starts_with("VIP"))
        .or_else(|| src["128"].as_str().filter(|u| !u.is_empty() && !u.starts_with("VIP")))
        .context("Zing MP3 returned no playable stream")?;
    Ok(if url.starts_with("//") { format!("https:{url}") } else { url.to_owned() })
}

fn normalize_zing_thumb(url: &str) -> String {
    if url.starts_with("//") { format!("https:{url}") } else { url.to_owned() }
}

fn split_artist_links(s: &str) -> Vec<Link> {
    s.split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| Link { name: a.to_owned(), id: None })
        .collect()
}

// ------------------------------------------------------------------ Spotify helpers

fn spotify_track_to_model(t: spotify::Track) -> Track {
    let raw_id = t.uri.as_deref().and_then(|u| u.strip_prefix("spotify:track:")).unwrap_or("");
    let id = if raw_id.is_empty() {
        format!("sp:{}:{}", norm_title(&t.name), t.artists.first().map(String::as_str).unwrap_or_default())
    } else {
        format!("sp:{raw_id}")
    };
    let thumbs = t
        .art
        .map(|url| vec![Thumb { url: url.replace("00001e02", "0000b273"), width: 300, height: 300 }])
        .unwrap_or_default();
    Track {
        id,
        title: t.name,
        artists: t.artists.into_iter().map(|name| Link { name, id: None }).collect(),
        album: None,
        duration: t.duration,
        thumbs,
        track_nr: None,
        plays: None,
        music_video: false,
        video: false,
        explicit: false,
        stands_for: None,
    }
}

fn parse_spotify_search(v: &Value) -> (Vec<Track>, Vec<Card>) {
    let mut tracks = Vec::new();
    let mut playlists = Vec::new();

    let s2 = &v["data"]["searchV2"];
    if let Some(items) = s2["tracksV2"]["items"].as_array() {
        for item in items {
            let d = &item["item"]["data"];
            let Some(name) = d["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
            let Some(uri) = d["uri"].as_str().and_then(|u| u.strip_prefix("spotify:track:")) else { continue };
            let artists: Vec<Link> = d["artists"]["items"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|a| a["profile"]["name"].as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(|name| Link { name: name.to_owned(), id: None })
                .collect();
            let thumbs = spotify_sources_thumbs(&d["albumOfTrack"]["coverArt"]["sources"]);
            let album = d["albumOfTrack"]["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|name| Link { name: name.to_owned(), id: None });
            let duration = d["duration"]["totalMilliseconds"].as_u64().map(|ms| ((ms + 500) / 1000) as u32);
            tracks.push(Track {
                id: format!("sp:{uri}"),
                title: name.to_owned(),
                artists,
                album,
                duration,
                thumbs,
                track_nr: None,
                plays: None,
                music_video: false,
                video: false,
                explicit: false,
                stands_for: None,
            });
        }
    }

    if let Some(items) = s2["playlists"]["items"].as_array() {
        for item in items {
            let d = &item["data"];
            let Some(name) = d["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
            let Some(pid) = d["uri"].as_str().and_then(|u| u.strip_prefix("spotify:playlist:")) else { continue };
            let owner = d["ownerV2"]["data"]["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("spotify"));
            let thumbs = spotify_sources_thumbs(&d["images"]["items"][0]["sources"]);
            playlists.push(Card {
                title: name.to_owned(),
                subtitle: owner.map(str::to_owned).unwrap_or_else(|| crate::tr!("transfer-playlist").to_owned()),
                thumbs,
                target: Target::Playlist(format!("sp_pl:{pid}")),
                round: false,
                links: Vec::new(),
                album: None,
                wide: false,
            });
        }
    }

    (tracks, playlists)
}

fn spotify_sources_thumbs(v: &Value) -> Vec<Thumb> {
    v.as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|s| {
            Some(Thumb {
                url: s["url"].as_str()?.to_owned(),
                width: s["width"].as_u64().unwrap_or(300) as u32,
                height: s["height"].as_u64().unwrap_or(300) as u32,
            })
        })
        .collect()
}

// ------------------------------------------------------------------ Deduplication & Matching

/// Interleave all trending tracks from every source (**Apple Music**, **Spotify**,
/// **YouTube Music**, **Zing MP3**, **Deezer**, **SoundCloud**) in balanced round-robin order
/// with strict deduplication so **MY ALBUM** showcases hits from all sources right from the first card.
pub fn merge_all_trending_tracks(
    apple_music: Vec<Track>,
    spotify: Vec<Track>,
    ytm: Vec<Track>,
    zing: Vec<Track>,
    deezer: Vec<Track>,
    soundcloud: Vec<Track>,
) -> Vec<Track> {
    let total = apple_music.len() + spotify.len() + ytm.len() + zing.len() + deezer.len() + soundcloud.len();
    let mut out: Vec<Track> = Vec::with_capacity(total);
    let mut iters = [
        apple_music.into_iter(),
        spotify.into_iter(),
        ytm.into_iter(),
        zing.into_iter(),
        deezer.into_iter(),
        soundcloud.into_iter(),
    ];
    loop {
        let mut any = false;
        for iter in &mut iters {
            for t in iter.by_ref() {
                if !out.iter().any(|existing| is_same_track(existing, &t)) {
                    out.push(t);
                    any = true;
                    break;
                }
            }
        }
        if !any {
            break;
        }
    }
    out
}

/// Fast predictive query autocomplete from Google/YouTube Music Suggest (`~100-300ms`, no auth).
pub async fn google_yt_suggest(http: &reqwest::Client, query: &str, locale: Locale) -> Result<Vec<String>> {
    let resp: Value = http
        .get("https://suggestqueries.google.com/complete/search")
        .query(&[
            ("client", "firefox"),
            ("ds", "yt"),
            ("hl", locale.hl),
            ("gl", locale.gl),
            ("q", query),
        ])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let items = resp[1].as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(items
        .iter()
        .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
        .take(10)
        .collect())
}

/// Fast Vietnamese predictive autocomplete (artist names, song names, and playable cards) from Zing MP3.
pub async fn zing_suggest(http: &reqwest::Client, query: &str) -> Result<(Vec<String>, Vec<Card>)> {
    let resp: Value = http
        .get("https://ac.zingmp3.vn/complete")
        .query(&[("type", "artist,song,key,code"), ("num", "8"), ("query", query)])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let mut terms = Vec::new();
    let mut hits = Vec::new();
    let root = &resp["data"][0];

    if let Some(artists) = root["artist"].as_array() {
        for a in artists.iter().take(4) {
            if let Some(name) = a["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                terms.push(name.to_owned());
            }
        }
    }
    if let Some(songs) = root["song"].as_array() {
        for s in songs.iter().take(5) {
            let Some(sid) = s["id"].as_str().filter(|x| !x.is_empty()) else { continue };
            let Some(title) = s["name"].as_str().map(str::trim).filter(|t| !t.is_empty()) else { continue };
            let artist_str = s["artist"].as_str().map(str::trim).unwrap_or_default();
            if !artist_str.is_empty() {
                terms.push(format!("{title} {artist_str}"));
            } else {
                terms.push(title.to_owned());
            }
            let duration = s["duration"].as_str().and_then(|d| d.parse::<u32>().ok()).or_else(|| s["duration"].as_u64().map(|d| d as u32));
            let thumbs = s["thumb"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(|t| {
                    let url = if t.starts_with("http") { t.to_owned() } else { format!("https://photo-resize-zmp3.zmdcdn.me/w480_r1x1_jpeg/{}", t.trim_start_matches('/')) };
                    vec![Thumb { url, width: 480, height: 480 }]
                })
                .unwrap_or_default();
            let track = Track {
                id: format!("zg:{sid}:"),
                title: title.to_owned(),
                artists: split_artist_links(artist_str),
                album: None,
                duration,
                thumbs: thumbs.clone(),
                track_nr: None,
                plays: None,
                music_video: false,
                video: false,
                explicit: false,
                stands_for: None,
            };
            let subtitle = if artist_str.is_empty() {
                crate::tr!("ui-song").to_owned()
            } else {
                format!("{} • {artist_str}", crate::tr!("ui-song"))
            };
            hits.push(Card {
                title: title.to_owned(),
                subtitle,
                thumbs,
                target: Target::Song(track),
                round: false,
                links: Vec::new(),
                album: None,
                wide: false,
            });
        }
    }
    Ok((terms, hits))
}

/// Fast direct song hit predictions from Apple Music's public iTunes search endpoint.
pub async fn apple_music_suggest_hits(http: &reqwest::Client, query: &str, locale: Locale) -> Result<Vec<Card>> {
    let cc = if locale.gl.eq_ignore_ascii_case("VN") { "vn" } else { "us" };
    let resp: Value = http
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", query),
            ("media", "music"),
            ("entity", "song"),
            ("limit", "6"),
            ("country", cc),
        ])
        .header("User-Agent", YT_UA)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let tracks = parse_apple_music_search(&resp);
    Ok(tracks
        .into_iter()
        .map(|t| {
            let artist = t.artist_line();
            let subtitle = if artist.is_empty() {
                crate::tr!("ui-song").to_owned()
            } else {
                format!("{} • {artist}", crate::tr!("ui-song"))
            };
            Card {
                title: t.title.clone(),
                subtitle,
                thumbs: t.thumbs.clone(),
                target: Target::Song(t),
                round: false,
                links: Vec::new(),
                album: None,
                wide: false,
            }
        })
        .collect())
}

/// Merge and rank predictive autocomplete query terms and direct playable hits from
/// YouTube Music, Google/YT Suggest, Zing MP3, Apple Music, and the local TasteProfile.
pub fn merge_predictive_suggestions(
    query: &str,
    ytm_terms: Vec<crate::ytm::Suggestion>,
    ytm_hits: Vec<Card>,
    google_terms: Vec<String>,
    zing_terms: Vec<String>,
    zing_hits: Vec<Card>,
    am_hits: Vec<Card>,
    taste_artists: Vec<(String, f32)>,
) -> (Vec<crate::ytm::Suggestion>, Vec<Card>) {
    let q_folded = crate::recommend::fold_vi_ascii(query);

    struct TermScore {
        suggestion: crate::ytm::Suggestion,
        score: f32,
        sources: u8,
    }
    let mut by_key: HashMap<String, TermScore> = HashMap::new();
    let mut add_term = |text: String, forget: Option<String>, base_bonus: f32| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = crate::recommend::fold_vi_ascii(trimmed);
        if key.is_empty() {
            return;
        }
        let match_s = crate::recommend::fuzzy_match_score(&q_folded, &key);
        let len_penalty = (trimmed.chars().count() as f32 * 0.04).min(2.0);
        let score = match_s + base_bonus - len_penalty;
        if let Some(existing) = by_key.get_mut(&key) {
            existing.sources = existing.sources.saturating_add(1);
            // Multi-source consensus boost!
            existing.score = existing.score.max(score) + 2.8;
            if existing.suggestion.forget.is_none() && forget.is_some() {
                existing.suggestion.forget = forget;
            }
            // Prefer nicely capitalized / accented display form when equal folded key.
            let old_upper = existing.suggestion.text.chars().any(|c| c.is_uppercase());
            let new_upper = trimmed.chars().any(|c| c.is_uppercase());
            if !old_upper && new_upper {
                existing.suggestion.text = trimmed.to_owned();
            }
        } else {
            by_key.insert(
                key,
                TermScore {
                    suggestion: crate::ytm::Suggestion { text: trimmed.to_owned(), forget },
                    score,
                    sources: 1,
                },
            );
        }
    };

    for (i, s) in ytm_terms.into_iter().enumerate() {
        let hist_bonus = if s.forget.is_some() { 5.5 } else { 3.2 - (i as f32 * 0.25) };
        add_term(s.text, s.forget, hist_bonus);
    }
    for (i, t) in google_terms.into_iter().enumerate() {
        add_term(t, None, 3.0 - (i as f32 * 0.2));
    }
    for (i, t) in zing_terms.into_iter().enumerate() {
        add_term(t, None, 2.6 - (i as f32 * 0.2));
    }
    for (name, taste_score) in taste_artists {
        add_term(name, None, (taste_score * 0.35).clamp(1.0, 6.5));
    }

    let mut ranked_terms: Vec<TermScore> = by_key.into_values().collect();
    ranked_terms.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.sources.cmp(&a.sources)));
    let terms: Vec<crate::ytm::Suggestion> = ranked_terms.into_iter().take(7).map(|x| x.suggestion).collect();

    // Merge direct playable hits: YTM native (artists/albums/songs) + Apple Music + Zing MP3,
    // deduplicating tracks across sources so the top 5 hits are crisp and diverse.
    let mut hits: Vec<Card> = Vec::new();
    let mut seen_tracks: Vec<Track> = Vec::new();
    let mut seen_non_songs: HashSet<String> = HashSet::new();
    let mut push_hit = |hits: &mut Vec<Card>, c: Card| {
        if hits.len() >= 5 {
            return;
        }
        match &c.target {
            Target::Song(t) => {
                if !seen_tracks.iter().any(|existing| is_same_track(existing, t)) {
                    seen_tracks.push(t.clone());
                    hits.push(c);
                }
            }
            _ => {
                let k = format!("{:?}|{}", std::mem::discriminant(&c.target), crate::recommend::fold_vi_ascii(&c.title));
                if seen_non_songs.insert(k) {
                    hits.push(c);
                }
            }
        }
    };

    // Prioritize exact-matching YTM artists/albums first, then interleave Apple Music, YTM, Zing MP3 hits.
    let mut ytm_songs = Vec::new();
    for c in ytm_hits {
        if matches!(c.target, Target::Song(_)) {
            ytm_songs.push(c);
        } else {
            push_hit(&mut hits, c);
        }
    }
    let mut am_iter = am_hits.into_iter();
    let mut ytm_iter = ytm_songs.into_iter();
    let mut zg_iter = zing_hits.into_iter();
    while hits.len() < 5 {
        let mut any = false;
        if let Some(c) = am_iter.next() {
            push_hit(&mut hits, c);
            any = true;
        }
        if let Some(c) = ytm_iter.next() {
            push_hit(&mut hits, c);
            any = true;
        }
        if let Some(c) = zg_iter.next() {
            push_hit(&mut hits, c);
            any = true;
        }
        if !any {
            break;
        }
    }

    (terms, hits)
}

/// Fetch fresh candidate tracks for up to 3 seed artists concurrently across Apple Music and
/// Deezer (within a tight timeout) to feed the Spotify-style recommendation engine.
pub async fn recommend_candidates_for_artists(http: &reqwest::Client, locale: Locale, seed_artists: &[String]) -> Vec<Track> {
    if seed_artists.is_empty() {
        return Vec::new();
    }
    let budget = Duration::from_millis(3500);
    let mut futs = Vec::new();
    for artist in seed_artists.iter().take(3) {
        let q = artist.clone();
        let h1 = http.clone();
        let h2 = http.clone();
        futs.push(async move {
            let (am, dz) = tokio::join!(
                tokio::time::timeout(budget, apple_music_search(&h1, &q, locale)),
                tokio::time::timeout(budget, deezer_search(&h2, &q)),
            );
            let mut batch = Vec::new();
            if let Ok(Ok(v)) = am {
                batch.extend(v.into_iter().take(12));
            }
            if let Ok(Ok(v)) = dz {
                batch.extend(v.into_iter().take(10));
            }
            batch
        });
    }
    let groups = futures_util::future::join_all(futs).await;
    let mut out = Vec::new();
    for g in groups {
        out.extend(g);
    }
    out
}

/// Human-readable platform label for a track ID (used in MY ALBUM metadata).
pub fn track_source_label(id: &str) -> &'static str {
    if id.starts_with("am:") {
        "Apple Music"
    } else if id.starts_with("sp:") {
        "Spotify"
    } else if id.starts_with("zg:") {
        "Zing MP3"
    } else if id.starts_with("dz:") {
        "Deezer"
    } else if id.starts_with("sc:") {
        "SoundCloud"
    } else {
        "Muziz"
    }
}

/// Merge tracks across ALL integrated music sources with strict priority and deduplication:
/// **Apple Music → Spotify → YouTube Music → Other sources (Deezer, SoundCloud, Zing MP3)**.
///
/// Whenever the same song appears across multiple sources, the higher-priority source always
/// wins the slot and appears first in the results list.
#[cfg_attr(not(test), allow(dead_code))]
pub fn merge_search_tracks_all(
    apple_music: Vec<Track>,
    spotify: Vec<Track>,
    ytm: Vec<Track>,
    deezer: Vec<Track>,
    soundcloud: Vec<Track>,
    zing: Vec<Track>,
) -> Vec<Track> {
    let total = apple_music.len() + spotify.len() + ytm.len() + deezer.len() + soundcloud.len() + zing.len();
    let mut out: Vec<Track> = Vec::with_capacity(total);
    let mut push_unique = |t: Track| -> bool {
        if !out.iter().any(|existing| is_same_track(existing, &t)) {
            out.push(t);
            true
        } else {
            false
        }
    };

    // 1. Apple Music (highest priority)
    for t in apple_music {
        push_unique(t);
    }
    // 2. Spotify (second priority)
    for t in spotify {
        push_unique(t);
    }
    // 3. YouTube Music (third priority)
    for t in ytm {
        push_unique(t);
    }
    // 4. Other sources (fair round-robin of unique hits: Deezer -> SoundCloud -> Zing MP3)
    let mut dz_iter = deezer.into_iter();
    let mut sc_iter = soundcloud.into_iter();
    let mut zg_iter = zing.into_iter();
    loop {
        let mut any = false;
        for t in dz_iter.by_ref() {
            if push_unique(t) {
                any = true;
                break;
            }
        }
        for t in sc_iter.by_ref() {
            if push_unique(t) {
                any = true;
                break;
            }
        }
        for t in zg_iter.by_ref() {
            if push_unique(t) {
                any = true;
                break;
            }
        }
        if !any {
            break;
        }
    }
    out
}

fn is_generic_query_token(tok: &str) -> bool {
    matches!(tok, "nhac" | "bai" | "hat" | "song" | "music" | "audio" | "official" | "mv" | "video" | "mp3" | "the" | "and" | "of")
}

fn is_remix_or_dj_query(q_folded: &str) -> bool {
    ["remix", "nonstop", "vinahey", "vinahouse", "mashup", "lofi", "lo-fi", "dj", "mix", "lien khuc", "lk ", "speed up", "sped up", "slowed", "tet", "xuan"]
        .iter()
        .any(|kw| q_folded.contains(kw))
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack.split(|c: char| !c.is_alphanumeric()).any(|w| w == needle)
}

fn synonym_credit(tok: &str, haystack: &str) -> f32 {
    let alts: &[&str] = match tok {
        "tet" => &["xuan", "nam moi", "chuc mung nam moi"],
        "xuan" => &["tet"],
        "remix" => &["nonstop", "vinahey", "vinahouse", "dj", "edm"],
        "nonstop" => &["remix", "vinahey", "vinahouse", "dj", "lien khuc"],
        "vinahey" | "vinahouse" => &["remix", "nonstop", "dj"],
        "buon" => &["sad", "ballad"],
        "lofi" => &["chill", "acoustic"],
        _ => &[],
    };
    if alts.iter().any(|a| haystack.contains(a)) { 0.48 } else { 0.0 }
}

/// Query-aware relevance score for a candidate track across all integrated music sources.
/// Returns `(score, core_token_matches)` so 0-match external fallback tracks can be filtered out
/// rather than polluting Top Result & Songs (e.g. generic V-Pop hits appearing for `"nhạc tết remix 2027"`).
fn score_track_for_query(
    t: &Track,
    q_folded: &str,
    tokens: &[String],
    core_tokens: &[String],
    remix_intent: bool,
    source_idx: usize,
    raw_rank: usize,
) -> (f32, usize) {
    if q_folded.is_empty() {
        let base = match source_idx {
            0 => 70.0,
            1 => 65.0,
            2 => 60.0,
            _ => 50.0,
        };
        return (base - raw_rank as f32 * 0.4, 1);
    }
    let title_f = crate::recommend::fold_vi_ascii(&t.title);
    let artist_f = crate::recommend::fold_vi_ascii(&t.artist_line());
    let album_f = t.album.as_ref().map(|a| crate::recommend::fold_vi_ascii(&a.name)).unwrap_or_default();
    let combined = format!("{title_f} {artist_f} {album_f}");

    let mut score = 0.0f32;
    if title_f == q_folded {
        score += 120.0;
    } else if title_f.starts_with(q_folded) {
        score += 85.0;
    } else if title_f.contains(q_folded) {
        score += 68.0;
    } else if combined.contains(q_folded) {
        score += 52.0;
    }

    let check_tokens = if core_tokens.is_empty() { tokens } else { core_tokens };
    let mut weight_sum = 0.0f32;
    let mut matched_weight = 0.0f32;
    let mut core_matches = 0usize;

    for tok in tokens {
        let w = if is_generic_query_token(tok) && !core_tokens.is_empty() { 0.25 } else { 1.0 };
        weight_sum += w;
        let hit = if contains_word(&title_f, tok) {
            1.0
        } else if title_f.contains(tok.as_str()) {
            0.70
        } else if contains_word(&artist_f, tok) || contains_word(&album_f, tok) {
            0.78
        } else if artist_f.contains(tok.as_str()) || album_f.contains(tok.as_str()) {
            0.52
        } else {
            synonym_credit(tok, &combined)
        };
        if hit > 0.0 {
            matched_weight += w * hit;
            if check_tokens.iter().any(|c| c == tok) && hit >= 0.45 {
                core_matches += 1;
            }
        }
    }

    let coverage = if weight_sum > 0.0 { matched_weight / weight_sum } else { 0.0 };
    score += coverage * 72.0;
    if core_matches >= check_tokens.len() && !check_tokens.is_empty() {
        score += 24.0;
    }

    // Intent modifier alignment (remix, nonstop, acoustic, lofi, cover, live, karaoke, slowed, bolero).
    for modifier in ["remix", "nonstop", "vinahey", "vinahouse", "mashup", "lofi", "acoustic", "cover", "live", "karaoke", "beat", "slowed", "bolero"] {
        if q_folded.contains(modifier) {
            if combined.contains(modifier) || synonym_credit(modifier, &combined) > 0.0 {
                score += 22.0;
            } else {
                score -= 16.0;
            }
        }
    }
    // Explicit year match bonus (e.g. "2026", "2027").
    for tok in tokens {
        if tok.len() == 4 && tok.starts_with("20") && tok.chars().all(|c| c.is_ascii_digit()) {
            if title_f.contains(tok.as_str()) || album_f.contains(tok.as_str()) {
                score += 18.0;
            }
        }
    }

    if core_matches == 0 && !check_tokens.is_empty() {
        // Hard penalty for completely unrelated fallback songs returned by an external catalog.
        score -= 120.0;
    } else {
        // Subtle source quality & native-rank tie-breaker ONLY among genuinely relevant tracks.
        let source_bonus = if remix_intent {
            match source_idx {
                4 => 8.0, // SoundCloud shines for remixes/DJ/nonstop
                2 => 7.5, // YouTube Music
                6 => 7.0, // YouTube Web music mixes
                5 => 6.0, // Zing MP3
                0 => 5.0, // Apple Music
                1 => 5.0, // Spotify
                _ => 4.5, // Deezer
            }
        } else {
            match source_idx {
                0 => 7.0, // Apple Music
                1 => 6.5, // Spotify
                2 => 6.0, // YouTube Music
                5 => 5.0, // Zing MP3
                4 => 5.0, // SoundCloud
                3 => 4.5, // Deezer
                _ => 3.5, // YouTube Web fallback
            }
        };
        score += source_bonus + (10.0 - raw_rank as f32 * 0.4).max(0.0);
    }

    (score, core_matches)
}

/// Merge and rank tracks across ALL 6 music sources (plus YouTube music uploads for remix/nonstop
/// or sparse catalog queries) strictly by **query relevance first**, deduplicating identical songs
/// and dropping 0-match external fallback noise whenever relevant tracks exist.
#[allow(clippy::too_many_arguments)]
pub fn merge_search_tracks_ranked(
    apple_music: Vec<Track>,
    spotify: Vec<Track>,
    ytm: Vec<Track>,
    deezer: Vec<Track>,
    soundcloud: Vec<Track>,
    zing: Vec<Track>,
    yt_videos: Vec<Track>,
    query: &str,
) -> Vec<Track> {
    let q_folded = crate::recommend::fold_vi_ascii(query);
    let tokens: Vec<String> = q_folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2)
        .map(str::to_owned)
        .collect();
    let core_tokens: Vec<String> = tokens.iter().filter(|t| !is_generic_query_token(t)).cloned().collect();
    let remix_intent = is_remix_or_dj_query(&q_folded);
    let want_karaoke = is_karaoke_query(query);

    let mut unique: Vec<(Track, f32, usize)> = Vec::with_capacity(
        apple_music.len() + spotify.len() + ytm.len() + deezer.len() + soundcloud.len() + zing.len() + yt_videos.len(),
    );
    let ingest = |unique: &mut Vec<(Track, f32, usize)>, tracks: Vec<Track>, source_idx: usize| {
        for (raw_rank, t) in tracks.into_iter().enumerate() {
            let (sc, cm) = score_track_for_query(&t, &q_folded, &tokens, &core_tokens, remix_intent, source_idx, raw_rank);
            if let Some(existing) = unique.iter_mut().find(|(ex, _, _)| is_same_track(ex, &t)) {
                // Keep higher-priority source copy, but boost its score if another source corroborated it.
                existing.1 = existing.1.max(sc) + if cm > 0 { 2.5 } else { 0.0 };
                existing.2 = existing.2.max(cm);
            } else {
                unique.push((t, sc, cm));
            }
        }
    };

    ingest(&mut unique, apple_music, 0);
    ingest(&mut unique, spotify, 1);
    ingest(&mut unique, ytm, 2);
    ingest(&mut unique, deezer, 3);
    ingest(&mut unique, soundcloud, 4);
    ingest(&mut unique, zing, 5);

    let relevant_so_far = unique.iter().filter(|(_, _, cm)| *cm > 0).count();
    if remix_intent || relevant_so_far < 8 {
        let music_vids: Vec<Track> = yt_videos
            .into_iter()
            .filter(|t| want_karaoke || !is_karaoke_track(t))
            .collect();
        ingest(&mut unique, music_vids, 6);
    }

    let relevant_count = unique.iter().filter(|(_, _, cm)| *cm > 0).count();
    if relevant_count >= 3 && !q_folded.is_empty() {
        // Strip 0-match external catalog fallback noise (e.g. generic V-Pop hits on a remix search).
        unique.retain(|(t, _, cm)| *cm > 0 || !crate::model::is_external_id(&t.id));
    }

    unique.sort_by(|a, b| b.1.total_cmp(&a.1));
    unique.into_iter().map(|(t, _, _)| t).collect()
}

/// Merge & lightly rank album/playlist cards by relevance to `query`, filtering duplicates.
pub fn merge_search_cards_ranked(primary: Vec<Card>, extra: Vec<Card>, query: &str) -> Vec<Card> {
    let mut merged = merge_search_cards(primary, extra);
    let q_folded = crate::recommend::fold_vi_ascii(query);
    let tokens: Vec<String> = q_folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2 && !is_generic_query_token(s))
        .map(str::to_owned)
        .collect();
    if tokens.is_empty() {
        return merged;
    }
    let mut scored: Vec<(Card, f32, usize)> = merged
        .drain(..)
        .enumerate()
        .map(|(idx, c)| {
            let text = format!("{} {}", crate::recommend::fold_vi_ascii(&c.title), crate::recommend::fold_vi_ascii(&c.subtitle));
            let hits = tokens.iter().filter(|tok| text.contains(tok.as_str()) || synonym_credit(tok, &text) > 0.0).count();
            let mut s = (hits as f32 / tokens.len() as f32) * 60.0 + (8.0 - idx as f32 * 0.3).max(0.0);
            if text.contains(&q_folded) {
                s += 35.0;
            }
            if hits == 0 {
                s -= 40.0;
            }
            (c, s, idx)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    scored.into_iter().map(|(c, _, _)| c).collect()
}

/// Merge tracks across YouTube Music, Spotify, and Zing MP3 with strict deduplication
/// so identical songs from multiple sources appear once without overlapping results.
#[cfg_attr(not(test), allow(dead_code))]
pub fn merge_search_tracks(ytm: Vec<Track>, spotify: Vec<Track>, zing: Vec<Track>) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::with_capacity(ytm.len() + spotify.len() + zing.len());
    let mut push_unique = |t: Track| {
        if !out.iter().any(|existing| is_same_track(existing, &t)) {
            out.push(t);
        }
    };

    let mut ytm_iter = ytm.into_iter();
    for t in ytm_iter.by_ref().take(4) {
        push_unique(t);
    }

    // Interleave remaining YTM hits with unique Spotify & Zing MP3 results so external sources
    // appear high in search without drowning YTM native results.
    let mut sp_iter = spotify.into_iter();
    let mut zg_iter = zing.into_iter();
    loop {
        let mut any = false;
        if let Some(t) = ytm_iter.next() {
            push_unique(t);
            any = true;
        }
        if let Some(t) = sp_iter.next() {
            push_unique(t);
            any = true;
        }
        if let Some(t) = zg_iter.next() {
            push_unique(t);
            any = true;
        }
        if !any {
            break;
        }
    }
    out
}

/// Merge YouTube Web (ALL YouTube videos) and YouTube Music videos, ranked by relevance
/// to `query`. Keeps all distinct YouTube videos (music and non-music alike) while deduplicating
/// exact video IDs and cross-source duplicates, and demotes irrelevant YTM music-only filler
/// when YouTube Web already returned direct matches for a non-music query.
pub fn merge_search_videos(ytm: Vec<Track>, yt_web: Vec<Track>, query: &str) -> Vec<Track> {
    if is_karaoke_query(query) {
        let mut out = Vec::with_capacity(ytm.len() + yt_web.len());
        let mut seen_ids = HashSet::new();
        let mut push_unique = |t: Track, cross_check: bool| {
            if !seen_ids.insert(t.id.clone()) {
                return;
            }
            if cross_check && out.iter().any(|existing| is_same_track(existing, &t)) {
                return;
            }
            out.push(t);
        };
        let mut yt_iter = yt_web.into_iter();
        let mut ytm_iter = ytm.into_iter();
        for t in yt_iter.by_ref().take(6) {
            push_unique(t, false);
        }
        loop {
            let mut any = false;
            if let Some(t) = yt_iter.next() {
                push_unique(t, false);
                any = true;
            }
            if let Some(t) = ytm_iter.next() {
                push_unique(t, true);
                any = true;
            }
            if !any {
                break;
            }
        }
        return out;
    }

    let q_folded = crate::recommend::fold_vi_ascii(query);
    let tokens: Vec<String> = q_folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2 && !is_generic_query_token(s))
        .map(str::to_owned)
        .collect();

    let relevance = |t: &Track, idx: usize, is_yt_web: bool| -> (f32, usize) {
        let title_f = crate::recommend::fold_vi_ascii(&t.title);
        let artist_f = crate::recommend::fold_vi_ascii(&t.artist_line());
        let hay = format!("{title_f} {artist_f}");
        let hits = if tokens.is_empty() {
            usize::from(!q_folded.is_empty() && hay.contains(&q_folded))
        } else {
            tokens.iter().filter(|tok| hay.contains(tok.as_str())).count()
        };
        let denom = tokens.len().max(1) as f32;
        let mut score = (hits as f32 / denom) * 70.0;
        if !q_folded.is_empty() && title_f.contains(&q_folded) {
            score += 30.0;
        } else if !q_folded.is_empty() && artist_f.contains(&q_folded) {
            score += 20.0;
        }
        // Preserve YouTube Web's own ranking for general all-video queries.
        let order_bonus = (16.0 - idx as f32 * 0.45).max(0.0);
        score += order_bonus + if is_yt_web { 6.0 } else { 0.0 };
        if !tokens.is_empty() && hits == 0 {
            score -= if is_yt_web { 15.0 } else { 55.0 };
        }
        (score, hits)
    };

    let mut seen_ids = HashSet::new();
    let mut entries: Vec<(Track, f32, usize, bool, usize)> = Vec::with_capacity(yt_web.len() + ytm.len());
    for (idx, t) in yt_web.into_iter().enumerate() {
        if seen_ids.insert(t.id.clone()) {
            let (sc, hits) = relevance(&t, idx, true);
            entries.push((t, sc, hits, true, idx));
        }
    }
    let yt_relevant = entries.iter().filter(|(_, _, hits, _, _)| *hits > 0).count();
    for (idx, t) in ytm.into_iter().enumerate() {
        if !seen_ids.insert(t.id.clone()) {
            continue;
        }
        if entries.iter().any(|(existing, _, _, _, _)| is_same_track(existing, &t)) {
            continue;
        }
        let (sc, hits) = relevance(&t, idx, false);
        // Drop unrelated YouTube Music filler when YouTube Web already returned direct video hits.
        if !tokens.is_empty() && hits == 0 && yt_relevant >= 4 {
            continue;
        }
        entries.push((t, sc, hits, false, idx));
    }

    entries.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.4.cmp(&b.4)));
    entries.into_iter().map(|(t, _, _, _, _)| t).collect()
}

/// Append `extra` cards (e.g. Spotify playlists) to `primary`, skipping duplicate target IDs or titles.
pub fn merge_search_cards(mut primary: Vec<Card>, extra: Vec<Card>) -> Vec<Card> {
    let mut seen_targets: HashSet<String> = primary.iter().map(card_target_key).collect();
    let mut seen_names: Vec<(String, String)> = primary.iter().map(|c| (norm_title(&c.title), norm_text(&c.subtitle))).collect();

    for c in extra {
        let tk = card_target_key(&c);
        if !seen_targets.insert(tk) {
            continue;
        }
        let nt = norm_title(&c.title);
        if !nt.is_empty() && seen_names.iter().any(|(existing, _)| *existing == nt) {
            continue;
        }
        seen_names.push((nt, norm_text(&c.subtitle)));
        primary.push(c);
    }
    primary
}

fn card_target_key(c: &Card) -> String {
    match &c.target {
        Target::Album(id) => format!("al:{id}"),
        Target::Playlist(id) => format!("pl:{}", id.strip_prefix("VL").unwrap_or(id)),
        Target::Artist(id) => format!("ar:{id}"),
        Target::Song(t) => format!("sg:{}", t.id),
    }
}

pub fn is_karaoke_query(q: &str) -> bool {
    let f = norm_text(q);
    ["karaoke", "beat", "nhac song", "instrumental", "tone nam", "tone nu"].iter().any(|k| f.contains(k))
}

fn is_karaoke_track(t: &Track) -> bool {
    let f = norm_text(&t.title);
    let ch = t.artists.first().map(|a| norm_text(&a.name)).unwrap_or_default();
    ["karaoke", "beat", "nhac song", "instrumental", "tone nam", "tone nu"].iter().any(|k| f.contains(k) || ch.contains(k))
}

fn variant_kind_mask(title: &str) -> u32 {
    let f = norm_text(title);
    let mut mask = 0u32;
    let flags = [
        ("karaoke", 1 << 0),
        ("beat", 1 << 1),
        ("nhac song", 1 << 2),
        ("instrumental", 1 << 3),
        ("remix", 1 << 4),
        ("acoustic", 1 << 5),
        ("lofi", 1 << 6),
        ("cover", 1 << 7),
        ("live", 1 << 8),
        ("tone nam", 1 << 9),
        ("tone nu", 1 << 10),
    ];
    for (kw, bit) in flags {
        if f.contains(kw) {
            mask |= bit;
        }
    }
    mask
}

/// True when `a` and `b` represent the same song across sources (same ID, or same normalized
/// title + matching artist / closely matching duration). Distinct editions such as Karaoke,
/// Beat, Remix, Acoustic, Tone Nam/Nữ are never merged with the original song.
pub fn is_same_track(a: &Track, b: &Track) -> bool {
    if a.id == b.id {
        return true;
    }
    let ma = variant_kind_mask(&a.title);
    let mb = variant_kind_mask(&b.title);
    if ma != mb {
        return false;
    }
    // Keep different YouTube Karaoke/Beat uploads from distinct channels apart so users
    // can pick their preferred tone/beat.
    if (ma & 0b1111) != 0 {
        let ca = norm_artists(&a.artists);
        let cb = norm_artists(&b.artists);
        if !ca.is_empty() && !cb.is_empty() && !artists_overlap(&ca, &cb) {
            return false;
        }
    }
    let ta = norm_title(&a.title);
    let tb = norm_title(&b.title);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let titles_match = ta == tb || (ta.len() >= 10 && tb.len() >= 10 && (ta.contains(&tb) || tb.contains(&ta)) && duration_close(a.duration, b.duration, 4));
    if !titles_match {
        return false;
    }
    let aa = norm_artists(&a.artists);
    let ab = norm_artists(&b.artists);
    if aa.is_empty() || ab.is_empty() {
        return duration_close(a.duration, b.duration, 6);
    }
    artists_overlap(&aa, &ab) || duration_close(a.duration, b.duration, 3) && title_mentions_artist(a, &ab).or_else(|| title_mentions_artist(b, &aa)).unwrap_or(false)
}

/// Score a candidate YouTube Music track when resolving an external Spotify / Zing track for playback.
pub fn best_playable_match<'a>(target: &Track, candidates: &'a [Track]) -> Option<&'a Track> {
    let want_title = norm_title(&target.title);
    let want_artists = norm_artists(&target.artists);
    candidates
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| {
            let ct = norm_title(&c.title);
            let ca = norm_artists(&c.artists);
            let mut score = 0.0f32;
            if ct == want_title {
                score += 60.0;
            } else if ct.contains(&want_title) || want_title.contains(&ct) {
                score += 35.0;
            }
            if artists_overlap(&want_artists, &ca) {
                score += 35.0;
            }
            if let (Some(d1), Some(d2)) = (target.duration, c.duration) {
                let diff = d1.abs_diff(d2);
                if diff <= 3 {
                    score += 20.0;
                } else if diff <= 10 {
                    score += 10.0;
                } else if diff > 35 {
                    score -= 30.0;
                }
            }
            (c, score)
        })
        .filter(|(_, s)| *s >= 35.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
}

fn title_mentions_artist(t: &Track, other_artists: &[String]) -> Option<bool> {
    let full = norm_text(&t.title);
    Some(other_artists.iter().any(|a| a.len() >= 3 && full.contains(a)))
}

fn duration_close(a: Option<u32>, b: Option<u32>, max_diff: u32) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x.abs_diff(y) <= max_diff,
        _ => false,
    }
}

fn artists_overlap(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x == y || (x.len() >= 4 && y.len() >= 4 && (x.contains(y) || y.contains(x)))))
}

fn norm_artists(links: &[Link]) -> Vec<String> {
    links
        .iter()
        .flat_map(|l| l.name.split([',', '&', '×', ';']))
        .map(str::trim)
        .flat_map(|s| s.split(" feat. ").chain(s.split(" ft. ")).chain(s.split(" x ")).chain(s.split(" và ")))
        .map(norm_text)
        .filter(|s| !s.is_empty() && s != "various artists")
        .collect()
}

/// Normalize song title for cross-source deduplication while preserving edition markers
/// such as `remix`, `acoustic`, `cover`, `lofi`, `slowed`, or `live`.
pub fn norm_title(raw: &str) -> String {
    let mut s = raw.split('|').next().unwrap_or(raw).trim().to_owned();
    // Drop leading channel tags if written like "[Playlist] ..."? Keep real bracket edits cleanly:
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut rebuilt = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(i) = rest.find(open) {
            rebuilt.push_str(&rest[..i]);
            if let Some(j) = rest[i + 1..].find(close) {
                let inner = &rest[i + 1..i + 1 + j];
                if !is_noise_tag(inner) {
                    rebuilt.push(' ');
                    rebuilt.push_str(inner);
                }
                rest = &rest[i + 1 + j + 1..];
            } else {
                rebuilt.push_str(&rest[i..]);
                rest = "";
                break;
            }
        }
        rebuilt.push_str(rest);
        s = rebuilt;
    }
    let lowered = fold_text(&s);
    // Strip trailing "feat ..." / "ft ..." / "prod by ..." phrases from title
    let mut cut = lowered.as_str();
    for marker in [" feat ", " ft ", " featuring ", " official mv", " official music video", " official video", " official audio", " music video", " lyric video", " lyrics"] {
        if let Some(idx) = cut.find(marker) {
            cut = cut[..idx].trim();
        }
    }
    cut.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_noise_tag(tag: &str) -> bool {
    let f = fold_text(tag);
    if matches!(
        f.as_str(),
        "official" | "official video" | "official music video" | "official audio" | "official mv" | "mv" | "audio" | "lyrics" | "lyric" | "lyric video" | "hd" | "4k" | "single" | "ep" | "visualizer" | "vietsub" | "pinyin" | "performance"
    ) {
        return true;
    }
    (f.starts_with("feat ") || f.starts_with("ft ") || f.starts_with("cung voi ")) && !f.contains("remix")
}

fn norm_text(s: &str) -> String {
    fold_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fold_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.nfkd() {
        let c = match ch {
            'đ' | 'Đ' => 'd',
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            c if c.is_alphanumeric() && !('\u{0300}'..='\u{036f}').contains(&c) => c.to_lowercase().next().unwrap_or(c),
            c if ('\u{0300}'..='\u{036f}').contains(&c) => continue,
            _ => ' ',
        };
        out.push(c);
    }
    out
}

fn parse_mmss(s: &str) -> Option<u32> {
    let mut parts = s.trim().split(':').rev();
    let sec: u32 = parts.next()?.parse().ok()?;
    let min: u32 = parts.next()?.parse().ok()?;
    let hr: u32 = parts.next().and_then(|h| h.parse().ok()).unwrap_or(0);
    Some(hr * 3600 + min * 60 + sec)
}

/// Detected natural-language mood or listening context (Vietnamese & English) for smart search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoodContext {
    pub badge: &'static str,
    pub expanded_query: &'static str,
}

/// Detect whether `query` expresses a mood or listening scenario (e.g. "nhạc buồn trời mưa",
/// "nhạc không lời tập trung", "chill đêm khuya") and return an enriched search expansion.
pub fn detect_mood_context(query: &str) -> Option<MoodContext> {
    let f = fold_text(query);
    let q = f.split_whitespace().collect::<Vec<_>>().join(" ");
    if q.len() < 4 {
        return None;
    }
    let has_any = |needles: &[&str]| needles.iter().any(|n| q.contains(n));
    // Require either an explicit music/context cue or >= 2 mood words so normal song titles aren't misclassified.
    let explicit_cue = has_any(&[
        "nhac ", "nhac", "bai hat", "playlist", "mix", "music", "songs", "vibe", "mood", "chill", "lofi", "khong loi", "tap trung", "troi mua", "dem khuya", "hoc bai", "lam viec", "workout", "study", "focus", "sleep", "relax", "rainy",
    ]);
    if !explicit_cue {
        return None;
    }
    if has_any(&["khong loi", "tap trung", "hoc bai", "lam viec", "instrumental", "study", "focus", "deep work", "piano"]) {
        return Some(MoodContext {
            badge: "Ngữ cảnh: Tập trung & Không lời",
            expanded_query: "lofi instrumental piano study focus nhac khong loi tap trung",
        });
    }
    if has_any(&["troi mua", "ngay mua", "mua buon", "nhac buon", "tam trang", "chia tay", "co don", "sad", "rainy", "heartbreak", "melancholy"]) {
        return Some(MoodContext {
            badge: "Tâm trạng: Buồn & Trời mưa",
            expanded_query: "nhac buon chill troi mua ballad lofi acoustic tam trang",
        });
    }
    if has_any(&["dem khuya", "de ngu", "ngu ngon", "thu gian", "chill", "lofi", "sleep", "night", "relax", "ambient"]) {
        return Some(MoodContext {
            badge: "Tâm trạng: Chill & Thư giãn",
            expanded_query: "nhac chill dem khuya lofi thu gian ambient late night",
        });
    }
    if has_any(&["tap gym", "chay bo", "soi dong", "quay", "tiec", "disco", "workout", "gym", "party", "edm", "hype", "running"]) {
        return Some(MoodContext {
            badge: "Tâm trạng: Sôi động & Năng lượng",
            expanded_query: "nhac soi dong edm remix disco workout party dance energy",
        });
    }
    if has_any(&["ca phe", "cafe", "buoi sang", "acoustic", "morning", "coffee"]) {
        return Some(MoodContext {
            badge: "Ngữ cảnh: Cà phê & Acoustic",
            expanded_query: "nhac acoustic ca phe buoi sang chill guitar",
        });
    }
    None
}

/// A song identified by matching a remembered lyric snippet via LRCLIB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricSearchHit {
    pub title: String,
    pub artist: String,
    pub snippet: String,
}

/// Extract the best matching lyric line from plain/synced lyrics for `query_words`.
fn extract_lyric_snippet(lyrics: &str, query_folded: &str, query_words: &[&str]) -> Option<String> {
    if query_words.is_empty() {
        return None;
    }
    let clean_line = |raw: &str| -> String {
        let mut s = raw.trim();
        while s.starts_with('[')
            && let Some(end) = s.find(']')
        {
            s = s[end + 1..].trim();
        }
        s.to_owned()
    };
    let mut best: Option<(usize, String)> = None;
    let lines: Vec<String> = lyrics.lines().map(clean_line).filter(|l| !l.is_empty()).collect();
    for (idx, line) in lines.iter().enumerate() {
        let lf = fold_text(line);
        if !query_folded.is_empty() && lf.contains(query_folded) {
            return Some(line.clone());
        }
        // Check a 2-line window too so snippets spanning a line break still match.
        let window = if idx + 1 < lines.len() {
            format!("{lf} {}", fold_text(&lines[idx + 1]))
        } else {
            lf
        };
        let hits = query_words.iter().filter(|&&w| window.contains(w)).count();
        let need = if query_words.len() <= 2 { query_words.len() } else { (query_words.len() * 3).div_ceil(4) };
        if hits >= need && best.as_ref().is_none_or(|(b, _)| hits > *b) {
            best = Some((hits, line.clone()));
        }
    }
    best.map(|(_, line)| line)
}

/// Search LRCLIB for songs whose actual lyrics contain `query`, returning up to 4 unique
/// `(title, artist, matched_line)` hits so lyrics-snippet search can prioritize them first.
pub async fn search_lyrics_matches(http: &reqwest::Client, query: &str) -> Vec<LyricSearchHit> {
    let trimmed = query.trim();
    let folded = fold_text(trimmed);
    let words: Vec<&str> = folded.split_whitespace().filter(|w| w.len() >= 2).collect();
    // Require a lyric-like phrase (>= 2 meaningful words and >= 8 chars) to avoid noisy 1-word matches.
    if words.len() < 2 || folded.len() < 8 {
        return Vec::new();
    }
    let urls = crate::source_health::lyrics_urls("lrclib", "https://lrclib.net/api/search");
    let mut hits_json: Vec<serde_json::Value> = Vec::new();
    for base in urls {
        let req = http
            .get(&base)
            .query(&[("q", trimmed)])
            .header("User-Agent", "Muziz/1.1 (https://github.com/jungchanwan96-gif/muziz)")
            .timeout(std::time::Duration::from_millis(1800))
            .send()
            .await;
        if let Ok(resp) = req
            && resp.status().is_success()
            && let Ok(arr) = resp.json::<Vec<serde_json::Value>>().await
        {
            hits_json = arr;
            break;
        }
    }
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in hits_json {
        let title = item["trackName"].as_str().unwrap_or("").trim();
        let artist = item["artistName"].as_str().unwrap_or("").trim();
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let body = item["plainLyrics"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item["syncedLyrics"].as_str())
            .unwrap_or("");
        if body.is_empty() {
            continue;
        }
        if let Some(snippet) = extract_lyric_snippet(body, &folded, &words) {
            let key = format!("{}|{}", fold_text(title), fold_text(artist));
            if seen.insert(key) {
                out.push(LyricSearchHit {
                    title: title.to_owned(),
                    artist: artist.to_owned(),
                    snippet,
                });
                if out.len() >= 4 {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trk(id: &str, title: &str, artist: &str, duration: Option<u32>) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artists: if artist.is_empty() { vec![] } else { vec![Link { name: artist.into(), id: None }] },
            duration,
            ..Default::default()
        }
    }

    #[test]
    fn detects_vietnamese_and_english_mood_context_and_extracts_lyric_snippets() {
        let rain = detect_mood_context("nhạc buồn trời mưa").expect("rainy mood detected");
        assert!(rain.badge.contains("Buồn"));
        let focus = detect_mood_context("nhạc không lời tập trung").expect("focus mood detected");
        assert!(focus.badge.contains("Tập trung"));
        assert!(detect_mood_context("Sơn Tùng M-TP").is_none());

        let lrc = "[00:12.00] Chiều nay trời đổ mưa bay\n[00:16.50] Đành buông cánh tay em khi trái tim chẳng còn anh\n";
        let q = fold_text("đành buông cánh tay em");
        let words: Vec<&str> = q.split_whitespace().collect();
        let hit = extract_lyric_snippet(lrc, &q, &words).expect("lyric line matched");
        assert_eq!(hit, "Đành buông cánh tay em khi trái tim chẳng còn anh");
    }

    #[test]
    fn deduplicates_identical_tracks_across_ytm_spotify_and_zing() {
        let ytm = vec![
            trk("yt1", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(262)),
            trk("yt2", "Hãy Trao Cho Anh", "Sơn Tùng M-TP, Snoop Dogg", Some(246)),
        ];
        let sp = vec![
            trk("sp:123", "Nơi Này Có Anh (Single)", "Sơn Tùng M-TP", Some(262)),
            trk("sp:456", "Cơn Mưa Ngang Qua", "Sơn Tùng M-TP", Some(230)),
        ];
        let zg = vec![
            trk("zg:ZW79ZBE8:", "Nơi Này Có Anh (Official Audio)", "Sơn Tùng M-TP", Some(262)),
            trk("zg:ZNEW:", "Chúng Ta Của Hiện Tại (Remix)", "Sơn Tùng M-TP", Some(210)),
            trk("zg:ZORIG:", "Chúng Ta Của Hiện Tại", "Sơn Tùng M-TP", Some(301)),
        ];

        let merged = merge_search_tracks(ytm, sp, zg);
        let titles: Vec<&str> = merged.iter().map(|t| t.id.as_str()).collect();
        // Keep YTM `yt1`, drop duplicates `sp:123` and `zg:ZW79ZBE8:`, keep unique Spotify/Zing tracks,
        // and distinguish Remix from Original.
        assert!(titles.contains(&"yt1"));
        assert!(titles.contains(&"yt2"));
        assert!(!titles.contains(&"sp:123"));
        assert!(!titles.contains(&"zg:ZW79ZBE8:"));
        assert!(titles.contains(&"sp:456"));
        assert!(titles.contains(&"zg:ZNEW:"));
        assert!(titles.contains(&"zg:ZORIG:"));
        assert_eq!(titles.len(), 5);
    }

    #[test]
    fn merges_videos_and_cards_without_overlap() {
        let ytm_v = vec![trk("P8oEIJ9kaqM", "Đi Đêm Có Ngày Gặp Em", "Trúc Nhân", Some(286))];
        let yt_v = vec![
            trk("P8oEIJ9kaqM", "TRÚC NHÂN | ĐI ĐÊM CÓ NGÀY GẶP EM", "Trúc Nhân", Some(286)),
            trk("OtherVid123", "Bát Cơm Mặn", "Ong Bây Bi", Some(240)),
        ];
        let v = merge_search_videos(ytm_v, yt_v, "đi đêm có ngày gặp em");
        assert_eq!(v.len(), 2);

        // Karaoke videos must NOT be collapsed against the official video nor across different tones/channels.
        let orig = vec![trk("orig1", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(262))];
        let kara = vec![
            trk("k1", "[KARAOKE] Nơi Này Có Anh - Beat gốc", "NTV Music", Some(261)),
            trk("k2", "[Karaoke] Nơi Này Có Anh Tone Nữ", "Quang Minh Music", Some(261)),
        ];
        let vk = merge_search_videos(orig, kara, "nơi này có anh karaoke");
        assert_eq!(vk.len(), 3);
        assert_eq!(vk[0].id, "k1");
        assert_eq!(vk[1].id, "k2");

        let c1 = Card { title: "Top 50 - Vietnam".into(), subtitle: "Playlist".into(), thumbs: vec![], target: Target::Playlist("VLPL1".into()), round: false, links: vec![], album: None, wide: false };
        let c2 = Card { title: "Top 50 - Vietnam".into(), subtitle: "Spotify".into(), thumbs: vec![], target: Target::Playlist("sp_pl:1".into()), round: false, links: vec![], album: None, wide: false };
        let c3 = Card { title: "Hot Hits Vietnam".into(), subtitle: "Spotify".into(), thumbs: vec![], target: Target::Playlist("sp_pl:2".into()), round: false, links: vec![], album: None, wide: false };
        let cards = merge_search_cards(vec![c1], vec![c2, c3]);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[1].title, "Hot Hits Vietnam");
    }

    #[test]
    fn parses_youtube_music_featured_hits_and_trending_shelves() {
        let mk_item = |cid: &str, title: &str, badge: &str| {
            json!({
                "richItemRenderer": {
                    "content": {
                        "lockupViewModel": {
                            "contentId": cid,
                            "contentType": "LOCKUP_CONTENT_TYPE_STATION",
                            "metadata": {
                                "lockupMetadataViewModel": {
                                    "title": { "content": title },
                                    "metadata": {
                                        "contentMetadataViewModel": {
                                            "metadataRows": [
                                                { "metadataParts": [{ "text": { "content": "YouTube Music" } }] },
                                                { "metadataParts": [{ "text": { "content": "Xem toàn bộ danh sách" } }] }
                                            ]
                                        }
                                    }
                                }
                            },
                            "contentImage": {
                                "collectionThumbnailViewModel": {
                                    "primaryThumbnail": {
                                        "thumbnailViewModel": {
                                            "image": { "sources": [{ "url": "https://i9.ytimg.com/cover.jpg", "width": 1200, "height": 1200 }] },
                                            "overlays": [{
                                                "thumbnailOverlayBadgeViewModel": {
                                                    "thumbnailBadges": [{ "thumbnailBadgeViewModel": { "text": badge } }]
                                                }
                                            }]
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            })
        };
        let raw = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "richGridRenderer": {
                                    "contents": [
                                        {
                                            "richSectionRenderer": {
                                                "content": {
                                                    "richShelfRenderer": {
                                                        "title": { "runs": [{ "text": "Bảng xếp hạng" }] },
                                                        "contents": [mk_item("PL_skip", "100 video nhạc hàng đầu tại Việt Nam", "100 video")]
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "richSectionRenderer": {
                                                "content": {
                                                    "richShelfRenderer": {
                                                        "title": { "runs": [{ "text": "Những bản nhạc đình đám nhất hiện nay" }] },
                                                        "contents": [mk_item("RDCLAK5uy_hit", "The Hit List", "60 bài hát")]
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "richSectionRenderer": {
                                                "content": {
                                                    "richShelfRenderer": {
                                                        "title": { "runs": [{ "text": "Những bài hát mới và thịnh hành" }] },
                                                        "contents": [mk_item("RDCLAK5uy_rel", "RELEASED", "51 bài hát")]
                                                    }
                                                }
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let shelves = parse_youtube_music_featured_shelves(&raw);
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[0].title, "Những bản nhạc đình đám nhất hiện nay");
        assert_eq!(shelves[1].title, "Những bài hát mới và thịnh hành");
        let ShelfKind::Cards(c0) = &shelves[0].kind else { panic!("expected cards") };
        assert_eq!(c0[0].title, "The Hit List");
        assert_eq!(c0[0].subtitle, "Muziz • 60 bài hát");
        assert!(!c0[0].wide);
        let ShelfKind::Cards(c1) = &shelves[1].kind else { panic!("expected cards") };
        assert_eq!(c1[0].title, "RELEASED");
        assert_eq!(c1[0].subtitle, "Muziz • 51 bài hát");
    }

    #[test]
    fn parses_all_youtube_videos_and_prioritizes_non_music_youtube_results() {
        let raw = json!({
            "contents": {
                "twoColumnSearchResultsRenderer": {
                    "primaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "itemSectionRenderer": {
                                        "contents": [
                                            {
                                                "videoRenderer": {
                                                    "videoId": "yt_tech_1",
                                                    "title": { "runs": [{ "text": "Đánh giá MacBook Pro M4 chi tiết" }] },
                                                    "ownerText": { "runs": [{ "text": "Duy Thẩm", "navigationEndpoint": { "browseEndpoint": { "browseId": "UCduytham" } } }] },
                                                    "lengthText": { "simpleText": "14:22" }
                                                }
                                            },
                                            {
                                                "shelfRenderer": {
                                                    "content": {
                                                        "verticalListRenderer": {
                                                            "items": [
                                                                {
                                                                    "videoRenderer": {
                                                                        "videoId": "yt_tech_2",
                                                                        "title": { "simpleText": "So sánh MacBook Pro M4 vs M3" },
                                                                        "ownerText": { "simpleText": "Vật Vờ Studio" },
                                                                        "lengthText": { "simpleText": "18:05" }
                                                                    }
                                                                }
                                                            ]
                                                        }
                                                    }
                                                }
                                            }
                                        ]
                                    }
                                },
                                {
                                    "continuationItemRenderer": {
                                        "continuationEndpoint": {
                                            "continuationCommand": { "token": "next_yt_page_token" }
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });
        let page = parse_youtube_search_page(&raw, 40);
        assert_eq!(page.tracks.len(), 2);
        assert_eq!(page.tracks[0].id, "yt_tech_1");
        assert_eq!(page.tracks[0].artists[0].id.as_deref(), Some("UCduytham"));
        assert_eq!(page.tracks[1].id, "yt_tech_2");
        assert_eq!(page.continuation.as_deref(), Some("next_yt_page_token"));

        // Non-music YouTube results must rank ahead of unrelated YTM music filler.
        let ytm_filler = vec![trk("music_filler", "Bài Hát Không Liên Quan", "Ca Sĩ A", Some(210))];
        let yt_web = vec![
            trk("yt1", "Đánh giá MacBook Pro M4", "Duy Thẩm", Some(862)),
            trk("yt2", "MacBook Pro M4 thực tế", "Vật Vờ", Some(900)),
            trk("yt3", "Mở hộp MacBook Pro M4", "Tinh Tế", Some(700)),
            trk("yt4", "Review MacBook Pro M4 sau 1 tháng", "Schannel", Some(810)),
        ];
        let merged = merge_search_videos(ytm_filler, yt_web, "đánh giá macbook pro m4");
        assert_eq!(merged.len(), 4);
        assert_eq!(merged[0].id, "yt1");
    }

    #[test]
    fn best_playable_match_picks_exact_track() {
        let target = trk("sp:1", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(262));
        let cands = vec![
            trk("wrong", "Nơi Này Có Anh (Cover)", "Ai Đó", Some(190)),
            trk("right", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(261)),
        ];
        assert_eq!(best_playable_match(&target, &cands).map(|t| t.id.as_str()), Some("right"));
    }

    #[test]
    fn parses_apple_music_deezer_and_soundcloud_charts() {
        let am_json = json!({
            "feed": {
                "results": [{
                    "id": "1801234567",
                    "name": "Bắc Bling",
                    "artistName": "Hòa Minzy, NS Xuân Hinh",
                    "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music/100x100bb.jpg"
                }]
            }
        });
        let am = parse_apple_music_chart(&am_json);
        assert_eq!(am.len(), 1);
        assert_eq!(am[0].title, "Bắc Bling");
        assert!(am[0].thumbs[0].url.contains("500x500bb.jpg"));
        let Target::Song(ref am_t) = am[0].target else { panic!("expected song") };
        assert_eq!(am_t.id, "am:1801234567");
        assert!(crate::model::is_external_id(&am_t.id));

        let dz_json = json!({
            "data": [{
                "id": 3135556,
                "title": "Harder, Better, Faster, Stronger",
                "duration": 224,
                "explicit_lyrics": false,
                "artist": { "name": "Daft Punk" },
                "album": { "title": "Discovery", "cover_big": "https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg" }
            }]
        });
        let dz = parse_deezer_chart(&dz_json);
        assert_eq!(dz.len(), 1);
        let Target::Song(ref dz_t) = dz[0].target else { panic!("expected song") };
        assert_eq!(dz_t.id, "dz:3135556");
        assert_eq!(dz_t.duration, Some(224));
        assert!(crate::model::is_external_id(&dz_t.id));

        let sc_json = json!({
            "collection": [{
                "track": {
                    "id": 99887766,
                    "title": "Midnight Drift",
                    "duration": 185000,
                    "playback_count": 42000,
                    "artwork_url": "https://i1.sndcdn.com/artworks-abc-large.jpg",
                    "user": { "username": "DJ Echo" }
                }
            }]
        });
        let sc = parse_soundcloud_chart(&sc_json);
        assert_eq!(sc.len(), 1);
        assert!(sc[0].thumbs[0].url.ends_with("-t500x500.jpg"));
        let Target::Song(ref sc_t) = sc[0].target else { panic!("expected song") };
        assert_eq!(sc_t.id, "sc:99887766");
        assert_eq!(sc_t.duration, Some(185));
        assert!(crate::model::is_external_id(&sc_t.id));

        assert_eq!(
            extract_soundcloud_client_id(r#"var x={foo:1,client_id:"AbCdEfGhIjKlMnOpQrStUvWxYz012345",bar:2};"#).as_deref(),
            Some("AbCdEfGhIjKlMnOpQrStUvWxYz012345")
        );

        let am_al_json = json!({
            "feed": {
                "results": [{
                    "id": "6779205137",
                    "name": "HVL",
                    "artistName": "RPT MCK",
                    "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music/100x100bb.jpg"
                }]
            }
        });
        let am_al = parse_apple_music_albums(&am_al_json, "vn");
        assert_eq!(am_al.len(), 1);
        assert!(matches!(&am_al[0].target, Target::Album(id) if id == "am_al:6779205137:vn" && is_external_collection_id(id)));

        let dz_pl_json = json!({
            "data": [{
                "id": 4590807924_u64,
                "title": "Calm Piano",
                "nb_tracks": 200,
                "picture_big": "https://cdn-images.dzcdn.net/images/playlist/abc/500x500.jpg"
            }]
        });
        let dz_pl = parse_deezer_playlists(&dz_pl_json);
        assert_eq!(dz_pl.len(), 1);
        assert!(matches!(&dz_pl[0].target, Target::Playlist(id) if id == "dz_pl:4590807924" && is_external_collection_id(id)));
        assert!(is_external_collection_id("am_chart:vn"));
        assert!(is_external_collection_id("dz_chart:0"));
        assert!(is_external_collection_id("sc_chart:trending"));
        assert!(is_external_collection_id("zg_chart:vn"));
        assert!(is_external_collection_id("sp_chart:vn"));
        assert!(!is_external_collection_id("VLPL12345"));
    }

    #[test]
    fn search_priority_is_apple_music_then_spotify_then_ytm_then_others() {
        let am = vec![
            trk("am:1", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(262)),
        ];
        let sp = vec![
            trk("sp:1", "Nơi Này Có Anh (Single)", "Sơn Tùng M-TP", Some(262)),
            trk("sp:2", "Hãy Trao Cho Anh", "Sơn Tùng M-TP, Snoop Dogg", Some(246)),
        ];
        let ytm = vec![
            trk("yt:1", "Nơi Này Có Anh", "Sơn Tùng M-TP", Some(262)),
            trk("yt:2", "Hãy Trao Cho Anh", "Sơn Tùng M-TP, Snoop Dogg", Some(246)),
            trk("yt:3", "Lạc Trôi", "Sơn Tùng M-TP", Some(233)),
        ];
        let dz = vec![
            trk("dz:1", "Lạc Trôi", "Sơn Tùng M-TP", Some(233)),
            trk("dz:2", "Muộn Rồi Mà Sao Còn", "Sơn Tùng M-TP", Some(275)),
        ];
        let sc = vec![
            trk("sc:1", "Lạc Trôi (Remix)", "Sơn Tùng M-TP", Some(210)),
        ];
        let zg = vec![
            trk("zg:1:", "Cơn Mưa Ngang Qua", "Sơn Tùng M-TP", Some(230)),
        ];

        let merged = merge_search_tracks_all(am, sp, ytm, dz, sc, zg);
        let ids: Vec<&str> = merged.iter().map(|t| t.id.as_str()).collect();
        // Priority order: Apple Music (`am:1`) beats `sp:1` & `yt:1`, Spotify (`sp:2`) beats `yt:2`,
        // YTM (`yt:3`) beats `dz:1`, then unique tracks from Deezer, SoundCloud, Zing MP3 follow.
        assert_eq!(ids, vec!["am:1", "sp:2", "yt:3", "dz:2", "sc:1", "zg:1:"]);
    }

    #[test]
    fn ranked_search_filters_irrelevant_external_fallbacks_for_vietnamese_remix_queries() {
        let sp = vec![
            trk("sp:1", "Đừng Làm Trái Tim Anh Đau", "Sơn Tùng M-TP", Some(279)),
            trk("sp:2", "Lạ Lùng", "Vũ.", Some(261)),
            trk("sp:3", "Lối Nhỏ (feat. Phương Anh Đào)", "Đen", Some(252)),
        ];
        let ytm = vec![
            trk("yt:1", "Liên Khúc Nhạc Tết Remix 2027 Cực Sung", "DJ Vinahouse", Some(320)),
            trk("yt:2", "Nhạc Xuân Remix 2027 - Chúc Mừng Năm Mới", "Orinn Remix", Some(290)),
        ];
        let sc = vec![
            trk("sc:1", "Nonstop Nhạc Tết Remix 2027 Vinahey", "DJ Thái Hoàng", Some(340)),
        ];
        let yt_vid = vec![
            trk("ytv:1", "Nhạc Tết Remix 2027 Đón Xuân", "BD Media", Some(410)),
        ];
        let merged = merge_search_tracks_ranked(vec![], sp, ytm, vec![], sc, vec![], yt_vid, "nhạc tết remix 2027");
        assert!(merged.len() >= 4);
        assert!(!merged.iter().any(|t| t.id.starts_with("sp:")), "unrelated external fallbacks leaked: {merged:?}");
        assert!(merged[0].title.to_lowercase().contains("remix"));
        assert!(merged[0].title.to_lowercase().contains("2027"));
    }

    #[test]
    fn my_album_trending_interleaves_all_six_sources_and_deduplicates() {
        let am = vec![trk("am:1", "Song A", "Art 1", Some(200)), trk("am:2", "Song G", "Art 7", Some(210))];
        let sp = vec![trk("sp:1", "Song A", "Art 1", Some(200)), trk("sp:2", "Song B", "Art 2", Some(200))];
        let ytm = vec![trk("yt1", "Song C", "Art 3", Some(200))];
        let zg = vec![trk("zg:1:", "Song D", "Art 4", Some(200))];
        let dz = vec![trk("dz:1", "Song E", "Art 5", Some(200))];
        let sc = vec![trk("sc:1", "Song F", "Art 6", Some(200))];
        let merged = merge_all_trending_tracks(am, sp, ytm, zg, dz, sc);
        let ids: Vec<&str> = merged.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["am:1", "sp:2", "yt1", "zg:1:", "dz:1", "sc:1", "am:2"]);
        assert_eq!(track_source_label("am:1"), "Apple Music");
        assert_eq!(track_source_label("sp:2"), "Spotify");
        assert_eq!(track_source_label("yt1"), "Muziz");
        assert_eq!(track_source_label("zg:1:"), "Zing MP3");
        assert_eq!(track_source_label("dz:1"), "Deezer");
        assert_eq!(track_source_label("sc:1"), "SoundCloud");
    }

    #[test]
    fn predictive_suggestions_merge_consensus_diacritics_and_direct_hits() {
        let ytm_terms = vec![crate::ytm::Suggestion { text: "mr siro lắng nghe nước mắt".into(), forget: None }];
        let google_terms = vec!["mr siro".into(), "mr siro lắng nghe nước mắt".into(), "mr siro karaoke".into()];
        let zing_terms = vec!["Mr. Siro".into(), "Lắng Nghe Nước Mắt Mr. Siro".into()];
        let am_hits = vec![Card {
            title: "Lắng Nghe Nước Mắt".into(),
            subtitle: "Bài hát • Mr. Siro • Apple Music".into(),
            thumbs: vec![],
            target: Target::Song(trk("am:10", "Lắng Nghe Nước Mắt", "Mr. Siro", Some(260))),
            round: false,
            links: vec![],
            album: None,
            wide: false,
        }];
        let zing_hits = vec![Card {
            title: "Lắng Nghe Nước Mắt".into(),
            subtitle: "Bài hát • Mr. Siro • Zing MP3".into(),
            thumbs: vec![],
            target: Target::Song(trk("zg:10:", "Lắng Nghe Nước Mắt", "Mr. Siro", Some(260))),
            round: false,
            links: vec![],
            album: None,
            wide: false,
        }];
        let taste = vec![("Mr. Siro".into(), 18.0)];
        let (terms, hits) = merge_predictive_suggestions(
            "mr siro",
            ytm_terms,
            vec![],
            google_terms,
            zing_terms,
            zing_hits,
            am_hits,
            taste,
        );
        assert!(!terms.is_empty());
        // Consensus term present in both YTM & Google ranks near the top, and exact duplicate song hits are collapsed to 1.
        assert!(terms.iter().any(|t| t.text.to_lowercase().contains("lắng nghe nước mắt")));
        assert_eq!(hits.len(), 1);
    }

    #[tokio::test]
    #[ignore]
    async fn live_multi_source_home_and_search() {
        let dir = std::env::temp_dir().join("ytm-rs-sources-test");
        std::fs::create_dir_all(&dir).unwrap();
        let http = crate::proxy::http();
        let hub = SourcesHub::new();
        let locale = crate::locale::Locale { hl: "vi", gl: "VN" };

        let shelves = hub.home_shelves(&http, &dir, locale).await;
        println!("HOME SHELVES: {}", shelves.len());
        for s in &shelves {
            println!("  shelf: {:?} (strap={:?}) -> {}", s.title, s.strapline, match &s.kind {
                ShelfKind::Cards(c) => format!("{} cards", c.len()),
                ShelfKind::Songs { tracks, rows } => format!("{} songs ({rows} rows)", tracks.len()),
            });
        }
        assert!(shelves.len() >= 3, "expected YouTube Music + Spotify + Zing MP3 shelves, got {}", shelves.len());

        let ext = search_external(&hub, &http, &dir, "Nơi Này Có Anh", locale).await;
        println!(
            "SEARCH: am={} sp_tracks={} sp_pl={} dz={} sc={} zing={} yt_vid={} karaoke={}",
            ext.apple_music_tracks.len(),
            ext.spotify_tracks.len(),
            ext.spotify_playlists.len(),
            ext.deezer_tracks.len(),
            ext.soundcloud_tracks.len(),
            ext.zing_tracks.len(),
            ext.yt_videos.len(),
            ext.karaoke_videos.len()
        );
        assert!(!ext.apple_music_tracks.is_empty(), "apple music search empty");
        assert!(!ext.spotify_tracks.is_empty(), "spotify search empty");
        assert!(!ext.deezer_tracks.is_empty(), "deezer search empty");
        assert!(!ext.soundcloud_tracks.is_empty(), "soundcloud search empty");
        assert!(!ext.zing_tracks.is_empty(), "zing search empty");
        assert!(!ext.yt_videos.is_empty(), "youtube search empty");
        assert!(!ext.karaoke_videos.is_empty(), "karaoke search empty");
    }

    /// Smoke test helper returning a clean temporary data directory for source checks.
    fn smoke_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("muziz-smoke-{tag}"));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_1_youtube_music() {
        let http = crate::proxy::http();
        let locale = crate::locale::Locale { hl: "vi", gl: "VN" };
        let t0 = Instant::now();
        let shelves = youtube_music_shelf(&http, locale).await.expect("YouTube Music home shelf failed");
        let vids = youtube_search(&http, "Nơi Này Có Anh", locale).await.expect("YouTube search failed");
        let suggest = google_yt_suggest(&http, "mr siro", locale).await.expect("Google/YT suggest failed");
        println!(
            "[OK] YouTube Music: {} shelves, {} search hits, {} suggestions ({} ms)",
            shelves.len(),
            vids.len(),
            suggest.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "YouTube Music home returned 0 shelves");
        assert!(!vids.is_empty(), "YouTube search returned 0 tracks");
        assert!(!suggest.is_empty(), "Google/YT suggest returned 0 terms");
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_2_apple_music() {
        let http = crate::proxy::http();
        let locale = crate::locale::Locale { hl: "vi", gl: "VN" };
        let t0 = Instant::now();
        let (shelves, chart) = fetch_apple_music_home(&http, locale).await.expect("Apple Music RSS home failed");
        let tracks = apple_music_search(&http, "Sơn Tùng M-TP", locale).await.expect("Apple Music search failed");
        let hits = apple_music_suggest_hits(&http, "mr siro", locale).await.expect("Apple Music suggest failed");
        let chart_n = chart.as_ref().map_or(0, |c| c.tracks.len());
        println!(
            "[OK] Apple Music: {} shelves, {} chart tracks, {} search tracks, {} suggest hits ({} ms)",
            shelves.len(),
            chart_n,
            tracks.len(),
            hits.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "Apple Music home returned 0 shelves");
        assert!(chart_n >= 20, "Apple Music chart unexpectedly short: {chart_n}");
        assert!(!tracks.is_empty(), "Apple Music search returned 0 tracks");
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_3_spotify() {
        let dir = smoke_dir("spotify");
        let hub = SourcesHub::new();
        let locale = crate::locale::Locale { hl: "vi", gl: "VN" };
        let t0 = Instant::now();
        let shelves = hub.spotify_home_shelves(&dir, locale).await.expect("Spotify home charts failed");
        let (tracks, playlists) = hub.spotify_search(&dir, "Nơi Này Có Anh").await.expect("Spotify desktop search failed");
        println!(
            "[OK] Spotify: {} shelves, {} search tracks, {} playlists ({} ms)",
            shelves.len(),
            tracks.len(),
            playlists.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "Spotify home returned 0 shelves");
        assert!(!tracks.is_empty(), "Spotify search returned 0 tracks");
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_4_zing_mp3() {
        let http = crate::proxy::http();
        let t0 = Instant::now();
        let (shelves, chart) = fetch_zing_home(&http).await.expect("Zing MP3 home chart failed");
        let tracks = zing_search(&http, "Nơi Này Có Anh").await.expect("Zing MP3 search failed");
        let (terms, hits) = zing_suggest(&http, "mr siro").await.expect("Zing MP3 suggest failed");
        let chart_n = chart.as_ref().map_or(0, |c| c.tracks.len());
        println!(
            "[OK] Zing MP3: {} shelves, {} chart tracks, {} search tracks, {} suggest terms, {} hits ({} ms)",
            shelves.len(),
            chart_n,
            tracks.len(),
            terms.len(),
            hits.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "Zing MP3 home returned 0 shelves");
        assert!(chart_n >= 20, "Zing MP3 chart unexpectedly short: {chart_n}");
        if std::env::var_os("GITHUB_ACTIONS").is_some() && tracks.is_empty() {
            println!("[OK] Zing MP3: ac.zingmp3.vn search is geo-restricted on US CI runners; realtime chart ({chart_n} tracks) verified live.");
        } else {
            assert!(!tracks.is_empty(), "Zing MP3 search returned 0 tracks");
        }
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_5_deezer() {
        let http = crate::proxy::http();
        let t0 = Instant::now();
        let (shelves, chart) = fetch_deezer_home(&http).await.expect("Deezer home chart failed");
        let tracks = deezer_search(&http, "Shape of You").await.expect("Deezer search failed");
        let chart_n = chart.as_ref().map_or(0, |c| c.tracks.len());
        println!(
            "[OK] Deezer: {} shelves, {} chart tracks, {} search tracks ({} ms)",
            shelves.len(),
            chart_n,
            tracks.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "Deezer home returned 0 shelves");
        assert!(chart_n >= 20, "Deezer chart unexpectedly short: {chart_n}");
        assert!(!tracks.is_empty(), "Deezer search returned 0 tracks");
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_source_6_soundcloud() {
        let http = crate::proxy::http();
        let t0 = Instant::now();
        let cid = discover_soundcloud_client_id(&http).await.expect("SoundCloud client_id discovery failed");
        let (shelves, chart) = fetch_soundcloud_trending(&http, &cid).await.expect("SoundCloud charts failed");
        let tracks = fetch_soundcloud_search(&http, "lofi chill", &cid).await.expect("SoundCloud search failed");
        let chart_n = chart.as_ref().map_or(0, |c| c.tracks.len());
        println!(
            "[OK] SoundCloud: client_id={}…, {} shelves, {} chart tracks, {} search tracks ({} ms)",
            &cid[..cid.len().min(6)],
            shelves.len(),
            chart_n,
            tracks.len(),
            t0.elapsed().as_millis()
        );
        assert!(!shelves.is_empty(), "SoundCloud charts returned 0 shelves");
        assert!(!tracks.is_empty(), "SoundCloud search returned 0 tracks");
    }

    /// Unified 6-source health check: probes all 6 music APIs concurrently and prints a
    /// structured latency/status table, failing with exact source names if any API drifted.
    #[tokio::test]
    #[ignore]
    async fn smoke_all_6_sources_report() {
        let dir = smoke_dir("all6");
        let http = crate::proxy::http();
        let hub = SourcesHub::new();
        let locale = crate::locale::Locale { hl: "vi", gl: "VN" };

        let check_yt = async {
            let t = Instant::now();
            let (s, q) = tokio::join!(youtube_music_shelf(&http, locale), youtube_search(&http, "Nơi Này Có Anh", locale));
            let res = s.and_then(|sh| q.map(|tr| (sh.len(), tr.len())));
            ("YouTube Music", t.elapsed().as_millis(), res)
        };
        let check_am = async {
            let t = Instant::now();
            let (h, q) = tokio::join!(fetch_apple_music_home(&http, locale), apple_music_search(&http, "Sơn Tùng M-TP", locale));
            let res = h.and_then(|(sh, _)| q.map(|tr| (sh.len(), tr.len())));
            ("Apple Music", t.elapsed().as_millis(), res)
        };
        let check_sp = async {
            let t = Instant::now();
            let res = async {
                let sh = hub.spotify_home_shelves(&dir, locale).await?;
                let (tracks, _) = hub.spotify_search(&dir, "Nơi Này Có Anh").await?;
                Ok::<_, anyhow::Error>((sh.len(), tracks.len()))
            }
            .await;
            ("Spotify", t.elapsed().as_millis(), res)
        };
        let check_zg = async {
            let t = Instant::now();
            let (h, q) = tokio::join!(fetch_zing_home(&http), zing_search(&http, "Nơi Này Có Anh"));
            let res = h.and_then(|(sh, _)| q.map(|tr| (sh.len(), tr.len())));
            ("Zing MP3", t.elapsed().as_millis(), res)
        };
        let check_dz = async {
            let t = Instant::now();
            let (h, q) = tokio::join!(fetch_deezer_home(&http), deezer_search(&http, "Shape of You"));
            let res = h.and_then(|(sh, _)| q.map(|tr| (sh.len(), tr.len())));
            ("Deezer", t.elapsed().as_millis(), res)
        };
        let check_sc = async {
            let t = Instant::now();
            let res = async {
                let cid = discover_soundcloud_client_id(&http).await?;
                let (sh, _) = fetch_soundcloud_trending(&http, &cid).await?;
                let tr = fetch_soundcloud_search(&http, "lofi chill", &cid).await?;
                Ok::<_, anyhow::Error>((sh.len(), tr.len()))
            }
            .await;
            ("SoundCloud", t.elapsed().as_millis(), res)
        };

        let results = tokio::join!(check_yt, check_am, check_sp, check_zg, check_dz, check_sc);
        let rows = [results.0, results.1, results.2, results.3, results.4, results.5];
        let mut failures = Vec::new();
        println!("=== Muziz 6-Source API Health Report ===");
        for (name, ms, res) in rows {
            match res {
                Ok((shelves, tracks)) if shelves > 0 && tracks > 0 => {
                    println!("  [OK]   {name:<15} | shelves={shelves:<2} | search={tracks:<3} | {ms} ms");
                }
                Ok((shelves, tracks)) => {
                    println!("  [WARN] {name:<15} | shelves={shelves:<2} | search={tracks:<3} | {ms} ms (empty response)");
                    failures.push(format!("{name} returned empty payload (shelves={shelves}, search={tracks})"));
                }
                Err(e) => {
                    println!("  [FAIL] {name:<15} | {ms} ms | {e:#}");
                    failures.push(format!("{name}: {e:#}"));
                }
            }
        }
        assert!(failures.is_empty(), "Degraded music source APIs detected:\n - {}", failures.join("\n - "));
    }
}
