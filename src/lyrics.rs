//! Time-synced lyrics from every source the Better Lyrics extension uses, parsed the way
//! its parsers (`@braccato/parsers`) parse them, so any of them can be shown and the
//! listener can switch between them.
//!
//! - The Better Lyrics API streams its providers as server-sent events: Better Lyrics
//!   (Apple-style TTML), BiniLyrics (TTML), LRCLib (LRC and plain), Legato (KuGou LRC) and
//!   Portato (QQ QRC). It dropped Musixmatch, as the extension did.
//! - Unison, the community lyrics service, answers a plain GET.
//! - YouTube Music's own Lyrics tab, plain text (see `ytm::lyrics`).
//! - LRCLib directly, by the song's bare title, when the stream brought nothing from it.
//! - The original's LRCLib lyrics, retimed for a speed edit with no synced lyrics.
//!
//! Better Lyrics is asked through the maintainer's caching proxy, which needs no token. Only
//! with `YTM_LYRICS_DIRECT=1` is the API itself the fallback: it needs a JWT, obtained by
//! exchanging a Cloudflare Turnstile token (see turnstile.rs). JWTs last 24 h and are cached
//! on disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

const API: &str = "https://lyrics.api.dacubeking.com/";
/// The maintainer's caching proxy in front of `API`, asked first for the Better Lyrics
/// stream. `YTM_LYRICS_SERVER` overrides it (e.g. `http://127.0.0.1:8787/` for `wrangler
/// dev`); empty or `off` skips it, so `API` is used only with `YTM_LYRICS_DIRECT`.
const LYRICS_PROXY: &str = "https://ytm-rs-lyrics.grapedjuice.workers.dev/";
const UNISON_API: &str = "https://unison.betterlyrics.org/lyrics";
const LRCLIB_SEARCH: &str = "https://lrclib.net/api/search";
const LYRICSPLUS_API: &str = "https://lyricsplus.binimum.org/v2/lyrics/get";
const ITUNES_SEARCH: &str = "https://itunes.apple.com/search";
const PAXSENIX_APPLE_LYRICS: &str = "https://lyrics.paxsenix.org/apple-music/lyrics";
const LYRICS_OVH: &str = "https://api.lyrics.ovh/v1/";
const NETEASE: &str = "https://music.163.com";
static NETEASE_ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_netease_enabled(enabled: bool) {
    NETEASE_ENABLED.store(enabled, Ordering::Relaxed);
}

/// One source of lyrics, in the extension's default priority order (its
/// `PROVIDER_CONFIGS`, with YouTube Music's own plain lyrics last instead of its two
/// YouTube sources).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Provider {
    BLyricsRich,
    UnisonRich,
    BinimumRich,
    LyricsPlusRich,
    AppleMusicRich,
    UnisonWord,
    PortatoRich,
    NeteaseWord,
    BLyricsSynced,
    UnisonSynced,
    BinimumSynced,
    LyricsPlusSynced,
    AppleMusicSynced,
    LrclibSynced,
    LegatoSynced,
    NeteaseSynced,
    /// Official manual YouTube video closed captions (TimedText CC), natively synced to the video.
    YoutubeCaptions,
    OriginalRetimed,
    /// Local Metal Whisper AI forced alignment synced directly against the playing audio stream.
    AiAligned,
    UnisonPlain,
    LrclibPlain,
    LyricsOvhPlain,
    NeteasePlain,
    YoutubePlain,
    /// Musixmatch lyrics a downloaded song kept from when it was a source. Never asked
    /// for, and not in the listener's order: shown after every source that is.
    #[serde(alias = "MusixmatchRich", alias = "MusixmatchSynced")]
    MusixmatchSaved,
}

/// How finely a provider's lyrics are timed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncKind {
    Syllable,
    Word,
    Line,
    Unsynced,
}

impl Provider {
    pub const ALL: [Provider; 24] = [
        Provider::BLyricsRich,
        Provider::UnisonRich,
        Provider::BinimumRich,
        Provider::LyricsPlusRich,
        Provider::AppleMusicRich,
        Provider::UnisonWord,
        Provider::PortatoRich,
        Provider::NeteaseWord,
        Provider::BLyricsSynced,
        Provider::UnisonSynced,
        Provider::BinimumSynced,
        Provider::LyricsPlusSynced,
        Provider::AppleMusicSynced,
        Provider::LrclibSynced,
        Provider::LegatoSynced,
        Provider::NeteaseSynced,
        Provider::YoutubeCaptions,
        Provider::OriginalRetimed,
        Provider::AiAligned,
        Provider::UnisonPlain,
        Provider::LrclibPlain,
        Provider::LyricsOvhPlain,
        Provider::NeteasePlain,
        Provider::YoutubePlain,
    ];

    /// The extension's key for it (also how the order is stored).
    pub fn key(self) -> &'static str {
        match self {
            Provider::BLyricsRich => "bLyrics-richsynced",
            Provider::UnisonRich => "unison-richsynced",
            Provider::BinimumRich => "binimum-richsynced",
            Provider::LyricsPlusRich => "lyricsplus-richsynced",
            Provider::AppleMusicRich => "apple-richsynced",
            Provider::UnisonWord => "unison-wordsynced",
            Provider::PortatoRich => "portato-richsynced",
            Provider::NeteaseWord => "netease-wordsynced",
            Provider::BLyricsSynced => "bLyrics-synced",
            Provider::UnisonSynced => "unison-synced",
            Provider::BinimumSynced => "binimum-synced",
            Provider::LyricsPlusSynced => "lyricsplus-synced",
            Provider::AppleMusicSynced => "apple-synced",
            Provider::LrclibSynced => "lrclib-synced",
            Provider::LegatoSynced => "legato-synced",
            Provider::NeteaseSynced => "netease-synced",
            Provider::YoutubeCaptions => "yt-captions",
            Provider::OriginalRetimed => "original-retimed",
            Provider::AiAligned => "ai-aligned",
            Provider::UnisonPlain => "unison-plain",
            Provider::LrclibPlain => "lrclib-plain",
            Provider::LyricsOvhPlain => "lyricsovh-plain",
            Provider::NeteasePlain => "netease-plain",
            Provider::YoutubePlain => "yt-lyrics",
            Provider::MusixmatchSaved => "musixmatch-saved",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// [`Self::from_key`], also for the saved Musixmatch lyrics a song was pinned to or
    /// timed for, under its key now or either it had as a source.
    pub fn from_pin_key(key: &str) -> Option<Self> {
        Self::from_key(key).or_else(|| Self::saved_key(key).then_some(Provider::MusixmatchSaved))
    }

    /// Whether `key` is the saved Musixmatch lyrics', now or from when it was a source.
    pub fn saved_key(key: &str) -> bool {
        matches!(key, "musixmatch-saved" | "musixmatch-richsync" | "musixmatch-synced")
    }

    pub fn name(self) -> &'static str {
        match self {
            Provider::BLyricsRich | Provider::BLyricsSynced => "Better Lyrics",
            Provider::UnisonRich | Provider::UnisonWord | Provider::UnisonSynced | Provider::UnisonPlain => "Unison",
            Provider::BinimumRich | Provider::BinimumSynced => "BiniLyrics",
            Provider::LyricsPlusRich | Provider::LyricsPlusSynced => "LyricsPlus",
            Provider::AppleMusicRich | Provider::AppleMusicSynced => "Apple Music",
            // Named by where they come from, as LRCLib through the same API is: Better
            // Lyrics' names for them don't say it (#507).
            Provider::PortatoRich => "QQ Music (Portato)",
            Provider::LrclibSynced | Provider::LrclibPlain => "LRCLib",
            Provider::LyricsOvhPlain => "Lyrics.ovh",
            Provider::LegatoSynced => "KuGou (Legato)",
            Provider::NeteaseWord | Provider::NeteaseSynced | Provider::NeteasePlain => "NetEase Cloud Music",
            Provider::OriginalRetimed => crate::tr!("player-lyrics-original-retimed"),
            Provider::AiAligned => "AI căn lời (Whisper)",
            Provider::YoutubeCaptions => "YouTube Video (CC)",
            Provider::YoutubePlain => "Muziz",
            Provider::MusixmatchSaved => "Musixmatch",
        }
    }

    pub fn is_unison(self) -> bool {
        matches!(self, Provider::UnisonRich | Provider::UnisonWord | Provider::UnisonSynced | Provider::UnisonPlain)
    }

    /// NetEase is only asked while one of these is on; they start off.
    pub fn is_netease(self) -> bool {
        matches!(self, Provider::NeteaseWord | Provider::NeteaseSynced | Provider::NeteasePlain)
    }

    /// True when timestamps are already native to the exact YouTube video timeline (e.g. CC or AI-aligned),
    /// so studio-to-MV intro/skit offsets must never be applied.
    pub fn is_video_native(self) -> bool {
        matches!(self, Provider::YoutubeCaptions | Provider::AiAligned)
    }

    pub fn sync(self) -> SyncKind {
        match self {
            Provider::BLyricsRich | Provider::UnisonRich | Provider::BinimumRich | Provider::LyricsPlusRich | Provider::AppleMusicRich => SyncKind::Syllable,
            Provider::UnisonWord | Provider::PortatoRich | Provider::NeteaseWord => SyncKind::Word,
            Provider::BLyricsSynced
            | Provider::UnisonSynced
            | Provider::BinimumSynced
            | Provider::LyricsPlusSynced
            | Provider::AppleMusicSynced
            | Provider::LrclibSynced
            | Provider::LegatoSynced
            | Provider::NeteaseSynced
            | Provider::YoutubeCaptions
            | Provider::OriginalRetimed
            | Provider::AiAligned
            | Provider::MusixmatchSaved => SyncKind::Line,
            Provider::UnisonPlain | Provider::LrclibPlain | Provider::LyricsOvhPlain | Provider::NeteasePlain | Provider::YoutubePlain => SyncKind::Unsynced,
        }
    }
}

/// How a set of lines is timed, decided from the lines themselves (`deriveSyncType`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Sync {
    None,
    Line,
    Word,
}

/// A timed piece of a line: a syllable, a word or several words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub start: i32,
    pub dur: i32,
    pub text: String,
    /// Background vocals, shown on their own row under the line.
    pub bg: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub start: i32,
    pub dur: i32,
    pub text: String,
    /// Empty for line-synced and plain lyrics.
    pub parts: Vec<Part>,
    /// Singer: `v1`, `v2`, … or `v1000` for everyone.
    pub agent: Option<String>,
    /// A gap of more than five seconds nobody sings over.
    pub instrumental: bool,
    /// Translations shipped with the lyrics, by language.
    pub translations: Vec<(String, String)>,
    /// Romanization shipped with the lyrics, and its timing when it has some.
    pub romanization: Option<String>,
    pub timed_roman: Vec<Part>,
}

impl Line {
    pub fn end(&self) -> i32 {
        self.start + self.dur
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub sync: Sync,
    pub provider: Provider,
    /// Language the source says the lyrics are in.
    pub language: Option<String>,
    pub songwriters: Vec<String>,
    /// Unison's credit: its song page and who submitted the lyrics.
    #[serde(default)]
    pub unison: Option<UnisonCredit>,
}

/// Unison asks every app to credit it and the lyrics' submitter, both linked.
#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct UnisonCredit {
    pub video_id: String,
    /// `submitter.displayName` and `submitter.keyId`.
    pub submitter: Option<(String, String)>,
}

impl UnisonCredit {
    pub fn song_url(&self) -> String {
        format!("https://unison.betterlyrics.org/song/{}", self.video_id)
    }

    pub fn submitter_url(key_id: &str) -> String {
        format!("https://unison.betterlyrics.org/curator/{key_id}")
    }
}

impl Lyrics {
    pub(crate) fn new(provider: Provider, lines: Vec<Line>, language: Option<String>, songwriters: Vec<String>) -> Option<Self> {
        if lines.is_empty() {
            return None;
        }
        let sync = derive_sync(&lines);
        Some(Self { lines, sync, provider, language, songwriters, unison: None })
    }

    /// True when this plain-text source has been upgraded with Muziz's automatic estimated timing
    /// so it renders with full karaoke sweep, auto-scroll, and 1-click manual sync.
    pub fn is_estimated(&self) -> bool {
        self.sync != Sync::None && self.provider.sync() == SyncKind::Unsynced
    }

    /// True when timestamps came directly from an authoritative synced provider (not estimated).
    pub fn is_real_synced(&self) -> bool {
        self.sync != Sync::None && self.provider.sync() != SyncKind::Unsynced
    }
}

/// `deriveSyncType`: richsync if any sung line has a part with a duration.
fn derive_sync(lines: &[Line]) -> Sync {
    if lines.iter().any(|l| !l.instrumental && l.parts.iter().any(|p| p.dur != 0)) {
        Sync::Word
    } else if lines.iter().all(|l| l.start == 0) {
        Sync::None
    } else {
        Sync::Line
    }
}

/// Every source that had lyrics for a song, in default priority order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LyricsSet {
    #[serde(deserialize_with = "known_sources")]
    pub sources: Vec<Lyrics>,
}

/// A downloaded song's saved lyrics without any source the app can't read: the rest of
/// the song's lyrics still do.
fn known_sources<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Lyrics>, D::Error> {
    let all = Vec::<Value>::deserialize(d)?;
    let mut sources: Vec<Lyrics> = all.into_iter().filter_map(|l| serde_json::from_value(l).ok()).collect();
    // Musixmatch's word and line timed lyrics both read as the one saved source: the first
    // with words sung is kept.
    let saved = |l: &Lyrics| l.provider == Provider::MusixmatchSaved;
    if let Some(keep) = sources.iter().position(|l| saved(l) && usable(l)).or_else(|| sources.iter().position(saved)) {
        let mut i = 0;
        sources.retain(|l| {
            i += 1;
            !saved(l) || i - 1 == keep
        });
    }
    Ok(sources)
}

impl LyricsSet {
    pub fn get(&self, p: Provider) -> Option<&Lyrics> {
        self.sources.iter().find(|l| l.provider == p)
    }

    /// Unison lyrics saved before they carried its credit get one crediting Unison alone,
    /// linked to `video_id`'s page there: who submitted them comes with the next fresh look.
    pub fn credit_unison(&mut self, video_id: &str) {
        for l in self.sources.iter_mut().filter(|l| l.provider.is_unison() && l.unison.is_none()) {
            l.unison = Some(UnisonCredit { video_id: video_id.to_owned(), submitter: None });
        }
    }
}

/// Lyrics worth showing: some line is sung (the extension's `hideInstrumentalOnly`).
pub fn usable(l: &Lyrics) -> bool {
    l.lines.iter().any(|x| !x.instrumental && !x.text.trim().is_empty())
}

/// Sources that have lyrics for a song, in the listener's `order` (switched-off ones
/// left out), then Musixmatch lyrics a download kept.
pub fn available(order: &[(Provider, bool)], set: &LyricsSet) -> Vec<Provider> {
    let saved = Some(Provider::MusixmatchSaved).filter(|p| set.get(*p).is_some_and(usable));
    order.iter().filter(|(p, on)| *on && set.get(*p).is_some_and(usable)).map(|(p, _)| *p).chain(saved).collect()
}

/// The source a song's lyrics come from: its pick when that has lyrics, else the first
/// in the listener's order that does (`orderByPin`, then fall through on failure).
pub fn choose(order: &[(Provider, bool)], pins: &HashMap<String, Provider>, video_id: &str, set: &LyricsSet) -> Option<Provider> {
    let available = available(order, set);
    pins.get(video_id).filter(|p| available.contains(p)).copied().or_else(|| available.first().copied())
}

/// Lyrics as LRC, a `[mm:ss.xx]` line each, for players that read timed lyrics from a
/// file's lyrics tag. A break nobody sings over is an empty timed line, so the last
/// line sung doesn't stay up through it. Lyrics without timing are just their words.
/// `shift_ms` is added to every stamp: the song's own timing, as set in the app.
pub fn to_lrc(l: &Lyrics, shift_ms: i32) -> String {
    if l.sync == Sync::None || l.is_estimated() {
        return plain_words(l);
    }
    let stamp = |ms: i32| {
        let cs = (ms + shift_ms).max(0) / 10;
        format!("[{:02}:{:02}.{:02}]", cs / 6000, cs / 100 % 60, cs % 100)
    };
    let mut out = Vec::with_capacity(l.lines.len());
    for (i, line) in l.lines.iter().enumerate() {
        if line.instrumental {
            out.push(stamp(line.start));
            continue;
        }
        let text = line.text.trim();
        if text.is_empty() {
            out.push(stamp(line.start));
            continue;
        }
        out.push(format!("{}{text}", stamp(line.start)));
        // A long quiet after this line that the lyrics don't mark: clear it at its end.
        let next = l.lines.get(i + 1);
        let quiet = next.map_or(line.dur > 0, |n| !n.instrumental && line.dur > 0 && n.start - line.end() > 5000);
        if quiet {
            out.push(stamp(line.end()));
        }
    }
    out.join("\n")
}

/// The words, a sung line each.
pub fn plain_words(l: &Lyrics) -> String {
    l.lines.iter().filter(|l| !l.instrumental).map(|l| l.text.trim()).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// A line's words as shown: its timed words joined, then the background vocals sung under
/// it. Lines without timed words are their text. Line breaks and indents between timed
/// words (formatted TTML) show as one space, and copy as one.
pub fn line_words(l: &Line) -> String {
    let joined = |bg: bool| l.parts.iter().filter(|p| p.bg == bg).map(|p| p.text.as_str()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let main = joined(false);
    if main.is_empty() {
        return l.text.trim().to_owned();
    }
    let bg = joined(true);
    if bg.is_empty() { main } else { format!("{main} {bg}") }
}

/// The lyrics to copy: a line each as shown, without times or the breaks nobody sings over.
pub fn copy_text(l: &Lyrics) -> String {
    l.lines.iter().filter(|l| !l.instrumental).map(line_words).collect::<Vec<_>>().join("\n").trim().to_owned()
}

// ------------------------------------------------------------------- API client

pub struct Client {
    http: reqwest::Client,
    jwt_file: PathBuf,
    webview_profile: PathBuf,
    jwt: tokio::sync::Mutex<Option<String>>,
    /// When the Turnstile challenge last failed; it isn't retried for a while, so
    /// every new song doesn't start another WebView2.
    challenge_failed: std::sync::Mutex<Option<std::time::Instant>>,
    /// When the lyrics proxy last failed; it isn't asked again for a while, so a dead one
    /// doesn't add its wait to every song.
    proxy_down: std::sync::Mutex<Option<std::time::Instant>>,
    /// The last few songs' lyrics, for replays and going back.
    recent: std::sync::Mutex<std::collections::VecDeque<(String, bool, LyricsSet)>>,
    /// What's kept between runs, behind `recent`.
    disk: std::sync::Arc<crate::lyrics_cache::DiskCache>,
}

const CHALLENGE_RETRY: Duration = Duration::from_secs(15 * 60);
/// How long a proxy that failed (unreachable, 5xx, 404) isn't asked again: while the API is
/// the fallback (`YTM_LYRICS_DIRECT`) songs go there meanwhile, so it can be long; without
/// it they just have no Better Lyrics, so the proxy is tried again soon.
const PROXY_RETRY_DIRECT: Duration = Duration::from_secs(5 * 60);
const PROXY_RETRY_ALONE: Duration = Duration::from_secs(60);
const RECENT: usize = 8;
/// How long lyrics kept on disk are believed, and a confirmed "no lyrics" (seconds).
const CACHE_TTL: u64 = 14 * 24 * 3600;
const CACHE_TTL_NONE: u64 = 3 * 24 * 3600;

pub struct Query<'a> {
    pub video_id: &'a str,
    pub song: &'a str,
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration: Option<u32>,
    /// The title and artist to match by name alone (LRCLib): see `ytm::lyrics_names`.
    pub bare_song: &'a str,
    pub main_artist: &'a str,
}

impl Client {
    pub fn new(http: reqwest::Client, data_dir: &Path) -> Self {
        let jwt_file = data_dir.join("lyrics_jwt");
        let cached = std::fs::read_to_string(&jwt_file).ok().filter(|t| jwt_seconds_left(t) > 3600);
        let disk = std::sync::Arc::new(crate::lyrics_cache::DiskCache::new(data_dir.join("lyrics_cache"), CACHE_TTL, CACHE_TTL_NONE));
        disk.sweep_in_background();
        Self {
            http,
            jwt_file,
            webview_profile: data_dir.join("webview-lyrics"),
            jwt: tokio::sync::Mutex::new(cached),
            challenge_failed: Default::default(),
            proxy_down: Default::default(),
            recent: Default::default(),
            disk,
        }
    }

    /// Fast memory + disk cache lookup for `video_id` without issuing any network requests.
    pub async fn cached(&self, video_id: &str) -> Option<LyricsSet> {
        let netease_on = NETEASE_ENABLED.load(Ordering::Relaxed);
        if let Some((_, _, l)) = self.recent.lock().unwrap().iter().find(|(id, on, _)| id == video_id && *on == netease_on) {
            return Some(l.clone());
        }
        let kept = tokio::task::spawn_blocking({
            let (disk, id) = (self.disk.clone(), video_id.to_owned());
            move || disk.load(&id, netease_on, crate::unix_secs())
        })
        .await
        .ok()
        .flatten()?;
        log::info!("lyrics cache: hit for {video_id} ({} sources)", kept.sources.len());
        if !kept.sources.is_empty() {
            self.remember(video_id, netease_on, &kept);
        }
        Some(kept)
    }

    /// Update the in-memory (and optionally on-disk) cache entry for `video_id`.
    pub fn cache_update(&self, video_id: &str, set: &LyricsSet, persist: bool) {
        let netease_on = NETEASE_ENABLED.load(Ordering::Relaxed);
        if !set.sources.is_empty() {
            self.remember(video_id, netease_on, set);
        }
        if persist {
            let (disk, id, keep) = (self.disk.clone(), video_id.to_owned(), set.clone());
            tokio::task::spawn_blocking(move || disk.store(&id, netease_on, &keep, crate::unix_secs()));
        }
    }

    /// Every source's lyrics for a song: the Better Lyrics stream, Unison, LRCLib, LyricsPlus,
    /// Apple Music, and `youtube` together.
    #[allow(dead_code)]
    pub async fn fetch(&self, q: &Query<'_>, youtube: impl Future<Output = anyhow::Result<Option<String>>> + Send) -> anyhow::Result<LyricsSet> {
        self.fetch_streaming(q, youtube, async { None }, |_| {}).await
    }

    /// Fetch lyrics from every provider concurrently from `t = 0`, invoking `on_partial`
    /// as soon as the fastest usable source lands (typically ~0.3–0.6s) and again whenever
    /// a higher-priority source arrives, so the UI never blocks on slow fallback timeouts.
    pub async fn fetch_streaming<F>(
        &self,
        q: &Query<'_>,
        youtube: impl Future<Output = anyhow::Result<Option<String>>> + Send,
        captions: impl Future<Output = Option<Lyrics>> + Send,
        mut on_partial: F,
    ) -> anyhow::Result<LyricsSet>
    where
        F: FnMut(LyricsSet),
    {
        use futures_util::stream::{FuturesUnordered, StreamExt};
        use std::pin::Pin;

        let netease_on = NETEASE_ENABLED.load(Ordering::Relaxed);
        if let Some(set) = self.cached(q.video_id).await {
            return Ok(set);
        }
        log::info!("lyrics cache: miss for {}", q.video_id);
        let started = std::time::Instant::now();

        type TaskFut<'a> = Pin<Box<dyn Future<Output = (Vec<Lyrics>, bool)> + Send + 'a>>;
        let mut futs: FuturesUnordered<TaskFut<'_>> = FuturesUnordered::new();

        futs.push(Box::pin(async move {
            match self.fetch_stream(q).await {
                Ok((s, clean)) => (s, clean),
                Err(e) => {
                    log::warn!("better lyrics failed: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match self.fetch_lrclib(q).await {
                Ok(s) => (s, true),
                Err(e) => {
                    log::info!("lrclib: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match self.fetch_lyricsplus(q).await {
                Ok(s) => (s, true),
                Err(e) => {
                    log::info!("lyricsplus: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match self.fetch_unison(q).await {
                Ok(s) => (s, true),
                Err(e) => {
                    log::info!("unison: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match self.fetch_apple_music(q).await {
                Ok(s) => (s, true),
                Err(e) => {
                    log::info!("apple music: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match youtube.await {
                Ok(text) => (text.and_then(|t| Lyrics::new(Provider::YoutubePlain, parse_plain(&t), None, vec![])).into_iter().collect(), true),
                Err(e) => {
                    log::info!("youtube lyrics: {e:#}");
                    (Vec::new(), false)
                }
            }
        }));
        futs.push(Box::pin(async move {
            match captions.await {
                Some(cc) => {
                    log::info!("lyrics: found official YouTube Video CC ({} lines) for {}", cc.lines.len(), q.video_id);
                    (vec![cc], true)
                }
                None => (Vec::new(), true),
            }
        }));
        if netease_on {
            futs.push(Box::pin(async move {
                match self.fetch_netease(q).await {
                    Ok(s) => (s, true),
                    Err(e) => {
                        log::info!("NetEase lyrics: {e:#}");
                        (Vec::new(), false)
                    }
                }
            }));
        }

        let mut sources: Vec<Lyrics> = Vec::new();
        let mut all_ok = true;
        let mut emitted_best: Option<(bool, usize)> = None;

        let rank_of = |p: Provider| Provider::ALL.iter().position(|x| *x == p).unwrap_or(usize::MAX);
        let merge_unique = |dst: &mut Vec<Lyrics>, incoming: Vec<Lyrics>| {
            for item in incoming {
                if !dst.iter().any(|e| e.provider == item.provider) {
                    dst.push(item);
                }
            }
        };

        while let Some((batch, ok)) = futs.next().await {
            all_ok &= ok;
            if batch.is_empty() {
                continue;
            }
            merge_unique(&mut sources, batch);
            let mut snap = sources.clone();
            sanitize_sources(&mut snap, q);
            snap.sort_by_key(|l| rank_of(l.provider));
            if let Some(top) = snap.first() {
                let is_synced = top.is_real_synced();
                let key = (is_synced, rank_of(top.provider));
                let improved = match emitted_best {
                    None => is_synced || started.elapsed() >= Duration::from_millis(1200),
                    Some((prev_synced, prev_rank)) => (is_synced && !prev_synced) || (is_synced == prev_synced && key.1 < prev_rank),
                };
                if improved {
                    emitted_best = Some(key);
                    on_partial(LyricsSet { sources: snap });
                }
            }
        }

        if let Some((title, edit, duration)) = original_lookup(q, &sources) {
            match self.search_lrclib(&title, q.main_artist).await {
                Ok(hits) => {
                    if let Some(orig) = from_lrclib_original(&hits, &title, q.main_artist, edit, duration) {
                        merge_unique(&mut sources, vec![orig]);
                    }
                }
                Err(e) => {
                    all_ok = false;
                    log::info!("lrclib original: {e:#}");
                }
            }
        }
        if !sources.iter().any(usable) {
            match self.fetch_lyrics_ovh(q).await {
                Ok(s) => merge_unique(&mut sources, s),
                Err(e) => {
                    all_ok = false;
                    log::info!("lyrics.ovh: {e:#}");
                }
            }
        }
        sanitize_sources(&mut sources, q);
        sources.sort_by_key(|l| rank_of(l.provider));
        let set = LyricsSet { sources };
        // Cache to disk when every source succeeded OR when we already secured timed/synced lyrics
        // (so a flaky fallback like lyrics.ovh timing out doesn't force a slow cold re-fetch next time).
        let has_synced = set.sources.iter().any(Lyrics::is_real_synced);
        if crate::lyrics_cache::cacheable(all_ok, q.duration) || (has_synced && q.duration.is_some_and(|d| d > 0)) {
            let (disk, id, keep) = (self.disk.clone(), q.video_id.to_owned(), set.clone());
            tokio::task::spawn_blocking(move || disk.store(&id, netease_on, &keep, crate::unix_secs()));
        } else {
            log::info!("lyrics cache: not kept for {}, a lyrics source failed or the song's length is unknown", q.video_id);
        }
        if !set.sources.is_empty() {
            self.remember(q.video_id, netease_on, &set);
        }
        Ok(set)
    }

    fn remember(&self, video_id: &str, netease_on: bool, set: &LyricsSet) {
        let mut recent = self.recent.lock().unwrap();
        recent.retain(|(id, on, _)| !(id == video_id && *on == netease_on));
        if recent.len() == RECENT {
            recent.pop_front();
        }
        recent.push_back((video_id.to_owned(), netease_on, set.clone()));
    }

    /// The stream's lyrics, and whether it was a clean answer (see `stream_clean`): from the
    /// lyrics proxy, and only with `YTM_LYRICS_DIRECT` set, straight from the API when the
    /// proxy can't answer. Without lyrics (and not clean, so not kept on disk) when the
    /// proxy can't answer and there's no direct fallback, or Better Lyrics is switched off.
    async fn fetch_stream(&self, q: &Query<'_>) -> anyhow::Result<(Vec<Lyrics>, bool)> {
        let route = lyrics_route(std::env::var("YTM_LYRICS_SERVER").ok().as_deref(), std::env::var("YTM_LYRICS_DIRECT").ok().as_deref());
        if route.proxy.is_none() && !route.direct {
            static NOTE: std::sync::Once = std::sync::Once::new();
            NOTE.call_once(|| log::info!("better lyrics: off (YTM_LYRICS_SERVER is off and YTM_LYRICS_DIRECT isn't set)"));
            return Ok((vec![], false));
        }
        let form = stream_form(q);
        let proxied = match &route.proxy {
            Some(base) => self.fetch_stream_proxy(base, route.direct, &form).await?,
            None => None,
        };
        let body = match proxied {
            Some(body) => body,
            None if route.direct => self.fetch_stream_direct(&form).await?,
            None => return Ok((vec![], false)),
        };
        let clean = stream_clean(&body);
        if !clean {
            log::info!("better lyrics: unclean answer: {}", body.chars().take(200).collect::<String>().replace('\n', " "));
        }
        Ok((from_stream(&body, q), clean))
    }

    /// The stream from the lyrics proxy at `base`, which needs no token. `None` when the
    /// proxy is down or couldn't answer (and, with `direct`, the API should be asked); an
    /// error when it refused the request itself (400), which the API would refuse too.
    async fn fetch_stream_proxy(&self, base: &str, direct: bool, form: &[(&str, String)]) -> anyhow::Result<Option<String>> {
        if self.proxy_down.lock().unwrap().is_some_and(|at| at.elapsed() < proxy_retry(direct)) {
            return Ok(None);
        }
        let next = if direct { "asking the API directly" } else { "no direct fallback" };
        let sent = self.http.post(format!("{base}v2/lyrics")).header(reqwest::header::USER_AGENT, USER_AGENT).form(form).timeout(Duration::from_secs(6)).send().await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                log::info!("lyrics proxy: unreachable, {next}: {e}");
                *self.proxy_down.lock().unwrap() = Some(std::time::Instant::now());
                return Ok(None);
            }
        };
        let status = resp.status();
        let cache = resp.headers().get("x-cache").and_then(|v| v.to_str().ok()).unwrap_or("-").to_owned();
        match proxy_answer(status) {
            ProxyAnswer::Use => match resp.text().await {
                Ok(body) => {
                    log::debug!("lyrics: via the proxy (x-cache: {cache})");
                    Ok(Some(body))
                }
                Err(e) => {
                    log::info!("lyrics proxy: answer cut off, {next}: {e}");
                    Ok(None)
                }
            },
            ProxyAnswer::Refused => anyhow::bail!("lyrics proxy refused the request ({status})"),
            ProxyAnswer::Fallback => {
                log::info!("lyrics proxy: {status} (x-cache: {cache}), {next}");
                if proxy_down_for(status) {
                    *self.proxy_down.lock().unwrap() = Some(std::time::Instant::now());
                }
                Ok(None)
            }
        }
    }

    /// The stream from the API itself, with a token from the Turnstile challenge.
    async fn fetch_stream_direct(&self, form: &[(&str, String)]) -> anyhow::Result<String> {
        let mut jwt = self.token(false).await?;
        for attempt in 0..2 {
            let mut form = form.to_vec();
            form.push(("token", jwt.clone()));
            let resp = self.http.post(format!("{API}v2/lyrics")).header(reqwest::header::USER_AGENT, USER_AGENT).form(&form).timeout(Duration::from_secs(20)).send().await?;
            if resp.status() == reqwest::StatusCode::FORBIDDEN && attempt == 0 {
                jwt = self.token(true).await?;
                continue;
            }
            let body = resp.error_for_status()?.text().await?;
            log::debug!("lyrics: from the API directly");
            return Ok(body);
        }
        unreachable!()
    }

    /// NetEase Cloud Music: the recording `netease_matches` picks, then its lyrics in every
    /// timing it has, with its translation and romanization.
    async fn fetch_netease(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        let (Some(duration), false) = (q.duration, q.main_artist.trim().is_empty()) else { return Ok(vec![]) };
        let bases = crate::source_health::lyrics_urls("netease", NETEASE);
        if bases.is_empty() {
            return Ok(vec![]);
        }
        let duration = duration.saturating_mul(1000);
        // Searched by the title before its translation: "孤勇者 - Warrior of the Darkness"
        // finds nothing.
        let query = format!("{} {}", netease_base(q.bare_song).as_deref().unwrap_or(q.bare_song), q.main_artist);
        let mut last_err = None;
        for base in bases {
            let base = base.trim_end_matches('/').to_owned();
            let get = |path: &str| self.http.get(format!("{base}{path}")).header(reqwest::header::REFERER, base.as_str())
                .header(reqwest::header::USER_AGENT, "Mozilla/5.0").timeout(Duration::from_secs(4));
            // `cloudsearch` lists artists' and songs' other names too ("Jay Chou" for 周杰伦).
            let found_res = async {
                let v: Value = get("/api/cloudsearch/pc").query(&[("s", query.as_str()), ("type", "1"), ("limit", "10")])
                    .send().await?.error_for_status()?.json().await?;
                anyhow::Ok(v)
            }.await;
            let found = match found_res {
                Ok(v) => v,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };
            let lyrics = |id: u64| async move {
                let lyrics: Value = get("/api/song/lyric/v1").query(&[("id", id.to_string().as_str()), ("lv", "-1"), ("tv", "-1"), ("rv", "-1"), ("yv", "-1")])
                    .send().await?.error_for_status()?.json().await?;
                anyhow::Ok(netease_lyrics(&lyrics, duration.min(i32::MAX as u32) as i32))
            };
            let mut ids = netease_matches(&found["result"]["songs"], q.bare_song, q.main_artist, duration).into_iter();
            let Some(id) = ids.next() else {
                crate::source_health::record_ok("netease");
                return Ok(vec![]);
            };
            let mut first = match lyrics(id).await {
                Ok(v) => {
                    crate::source_health::record_ok("netease");
                    v
                }
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };
            let word = |l: &Lyrics| l.provider == Provider::NeteaseWord;
            // A single can have its lyrics line by line where the album has each word timed
            // ("Lemon"): up to two more releases are asked for those, both at once. Only their
            // word timing is taken, so this release's lines and translation stay.
            if !first.iter().any(word) {
                let (a, b) = (ids.next(), ids.next());
                let ask = |id: Option<u64>| async move { if let Some(id) = id { Some(lyrics(id).await) } else { None } };
                let (a, b) = tokio::join!(ask(a), ask(b));
                for other in [a, b].into_iter().flatten() {
                    match other {
                        Ok(other) if other.iter().any(word) => {
                            first.extend(other.into_iter().filter(word));
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => log::info!("NetEase: another release's lyrics: {e:#}"),
                    }
                }
            }
            return Ok(first);
        }
        crate::source_health::record_fail("netease");
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("netease unavailable")))
    }

    async fn fetch_unison(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        let urls = crate::source_health::lyrics_urls("unison", UNISON_API);
        if urls.is_empty() {
            return Ok(vec![]);
        }
        let mut params = vec![("v", q.video_id.to_owned()), ("song", q.song.to_owned()), ("artist", q.artist.to_owned())];
        params.push(("duration", q.duration.unwrap_or(0).to_string()));
        if let Some(a) = q.album {
            params.push(("album", a.to_owned()));
        }
        let mut last_err = None;
        for url in urls {
            match self.http.get(&url).query(&params).timeout(Duration::from_secs(5)).send().await {
                Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                    crate::source_health::record_ok("unison");
                    return Ok(vec![]);
                }
                Ok(resp) => match resp.error_for_status() {
                    Ok(ok) => match ok.json::<Value>().await {
                        Ok(v) => {
                            crate::source_health::record_ok("unison");
                            return Ok(from_unison(&v["data"], q.video_id, q.duration.unwrap_or(0) as i32 * 1000));
                        }
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => last_err = Some(e.into()),
                },
                Err(e) => last_err = Some(e.into()),
            }
        }
        crate::source_health::record_fail("unison");
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("unison unavailable")))
    }

    /// LRCLib's best match by bare title and main artist (with fallback to channel artist when
    /// stage-name extraction changed `main_artist` so both catalog forms are covered).
    async fn fetch_lrclib(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        if q.bare_song.is_empty() || q.main_artist.is_empty() || q.duration.is_none_or(|d| d == 0) {
            return Ok(vec![]);
        }
        let dur_ms = q.duration.unwrap_or(0) as i32 * 1000;
        let hits = self.search_lrclib(q.bare_song, q.main_artist).await?;
        let mut found = from_lrclib_matched(&hits, q.bare_song, q.main_artist, dur_ms);
        if !found.iter().any(Lyrics::is_real_synced) {
            let alt_artist = q.artist.split([',', '&', '•']).next().unwrap_or("").trim();
            if !alt_artist.is_empty() && !names_equal(alt_artist, q.main_artist) {
                if let Ok(alt_hits) = self.search_lrclib(q.bare_song, alt_artist).await {
                    let alt = from_lrclib_matched(&alt_hits, q.bare_song, alt_artist, dur_ms);
                    if alt.iter().any(Lyrics::is_real_synced) {
                        found = alt;
                    } else if found.is_empty() {
                        found = alt;
                    }
                }
            }
        }
        Ok(found)
    }

    async fn search_lrclib(&self, title: &str, artist: &str) -> anyhow::Result<Vec<Value>> {
        let urls = crate::source_health::lyrics_urls("lrclib", LRCLIB_SEARCH);
        if urls.is_empty() {
            return Ok(vec![]);
        }
        let mut last_err = None;
        for url in urls {
            let res = self.http
                .get(&url)
                .query(&[("track_name", title), ("artist_name", artist)])
                // LRCLib asks clients to say who they are.
                .header(reqwest::header::USER_AGENT, concat!("Muziz/", env!("CARGO_PKG_VERSION"), " (https://github.com/jungchanwan96-gif/muziz)"))
                .timeout(Duration::from_millis(4500))
                .send()
                .await;
            match res {
                Ok(resp) => match resp.error_for_status() {
                    Ok(ok) => match ok.json::<Vec<Value>>().await {
                        Ok(v) => {
                            crate::source_health::record_ok("lrclib");
                            return Ok(v);
                        }
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => last_err = Some(e.into()),
                },
                Err(e) => last_err = Some(e.into()),
            }
        }
        crate::source_health::record_fail("lrclib");
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("lrclib unavailable")))
    }

    /// LyricsPlus public aggregator (Apple Music, LyricsPlus, Deezer, QQ Music, Musixmatch).
    async fn fetch_lyricsplus(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        let Some((title, artist)) = preferred_query_names(q) else { return Ok(vec![]) };
        let urls = crate::source_health::lyrics_urls("lyricsplus", LYRICSPLUS_API);
        if urls.is_empty() {
            return Ok(vec![]);
        }
        let mut params = vec![("title", title.to_owned()), ("artist", artist.to_owned())];
        if let Some(a) = q.album.map(str::trim).filter(|a| !a.is_empty()) {
            params.push(("album", a.to_owned()));
        }
        if let Some(d) = q.duration.filter(|d| *d > 0) {
            params.push(("duration", d.to_string()));
        }
        let mut last_err = None;
        for url in urls {
            match self.http.get(&url).query(&params).header(reqwest::header::USER_AGENT, USER_AGENT).timeout(Duration::from_secs(5)).send().await {
                Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                    crate::source_health::record_ok("lyricsplus");
                    return Ok(vec![]);
                }
                Ok(resp) => match resp.error_for_status() {
                    Ok(ok) => match ok.json::<Value>().await {
                        Ok(v) => {
                            crate::source_health::record_ok("lyricsplus");
                            return Ok(from_lyricsplus(&v, title, artist, q.duration.unwrap_or(0) as i32 * 1000));
                        }
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => last_err = Some(e.into()),
                },
                Err(e) => last_err = Some(e.into()),
            }
        }
        crate::source_health::record_fail("lyricsplus");
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("lyricsplus unavailable")))
    }

    /// Apple Music TTML directly via public iTunes track lookup and Paxsenix TTML mirror.
    async fn fetch_apple_music(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        let Some((title, artist)) = preferred_query_names(q) else { return Ok(vec![]) };
        let urls = crate::source_health::lyrics_urls("paxsenix_apple", PAXSENIX_APPLE_LYRICS);
        if urls.is_empty() {
            return Ok(vec![]);
        }
        let term = format!("{title} {artist}");
        let search: Value = self.http
            .get(ITUNES_SEARCH)
            .query(&[("term", term.as_str()), ("media", "music"), ("entity", "song"), ("limit", "10")])
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .timeout(Duration::from_secs(4))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let dur_ms = q.duration.unwrap_or(0);
        let ids = itunes_match_ids(&search["results"], title, artist, dur_ms.saturating_mul(1000));
        let mut last_err = None;
        for id in ids.into_iter().take(2) {
            let mut got_response = false;
            for url in &urls {
                match self.http
                    .get(url)
                    .query(&[("id", id.to_string().as_str()), ("ttml", "true"), ("v", "2")])
                    .header(reqwest::header::USER_AGENT, USER_AGENT)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                        crate::source_health::record_ok("paxsenix_apple");
                        got_response = true;
                        break;
                    }
                    Ok(resp) => match resp.error_for_status() {
                        Ok(ok) => match ok.json::<Value>().await {
                            Ok(v) => {
                                crate::source_health::record_ok("paxsenix_apple");
                                let out = from_apple_ttml(&v, dur_ms as i32 * 1000);
                                if !out.is_empty() {
                                    return Ok(out);
                                }
                                got_response = true;
                                break;
                            }
                            Err(e) => last_err = Some(e.into()),
                        },
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => last_err = Some(e.into()),
                }
            }
            if !got_response && last_err.is_some() {
                crate::source_health::record_fail("paxsenix_apple");
                return Err(last_err.unwrap());
            }
        }
        Ok(vec![])
    }

    /// Plain-lyrics fallback from Lyrics.ovh when synced and primary sources found nothing.
    async fn fetch_lyrics_ovh(&self, q: &Query<'_>) -> anyhow::Result<Vec<Lyrics>> {
        let Some((title, artist)) = preferred_query_names(q) else { return Ok(vec![]) };
        let urls = crate::source_health::lyrics_urls("lyrics_ovh", LYRICS_OVH);
        if urls.is_empty() {
            return Ok(vec![]);
        }
        let mut last_err = None;
        for base in urls {
            let Ok(mut url) = reqwest::Url::parse(&base) else { continue };
            if url.path_segments_mut().map(|mut p| { p.pop_if_empty().extend([artist, title]); }).is_err() {
                continue;
            }
            match self.http.get(url).header(reqwest::header::USER_AGENT, USER_AGENT).timeout(Duration::from_millis(3500)).send().await {
                Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                    crate::source_health::record_ok("lyrics_ovh");
                    return Ok(vec![]);
                }
                Ok(resp) => match resp.error_for_status() {
                    Ok(ok) => match ok.json::<Value>().await {
                        Ok(v) => {
                            crate::source_health::record_ok("lyrics_ovh");
                            return Ok(from_lyrics_ovh(&v));
                        }
                        Err(e) => last_err = Some(e.into()),
                    },
                    Err(e) => last_err = Some(e.into()),
                },
                Err(e) => last_err = Some(e.into()),
            }
        }
        crate::source_health::record_fail("lyrics_ovh");
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("lyrics.ovh unavailable")))
    }

    /// A valid JWT, from cache or by running the Turnstile challenge.
    async fn token(&self, force_new: bool) -> anyhow::Result<String> {
        let mut slot = self.jwt.lock().await;
        if let Some(t) = slot.as_ref().filter(|t| !force_new && jwt_seconds_left(t) > 60) {
            return Ok(t.clone());
        }
        if self.challenge_failed.lock().unwrap().is_some_and(|at| at.elapsed() < CHALLENGE_RETRY) {
            anyhow::bail!("lyrics verification failed recently; retrying later");
        }
        let profile = self.webview_profile.clone();
        let turnstile = match tokio::task::spawn_blocking(move || crate::turnstile::obtain(profile)).await? {
            Ok(t) => t,
            Err(e) => {
                *self.challenge_failed.lock().unwrap() = Some(std::time::Instant::now());
                return Err(e);
            }
        };
        // A failed token exchange is a failed challenge like any webview error; without
        // stamping the backoff here, every song re-ran the whole popup.
        let jwt = async {
            let resp: Value = self
                .http
                .post(format!("{API}verify-turnstile"))
                .json(&serde_json::json!({ "token": turnstile }))
                .timeout(Duration::from_secs(15))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            anyhow::Ok(resp["jwt"].as_str().ok_or_else(|| anyhow::anyhow!("no JWT in response"))?.to_owned())
        }
        .await
        .inspect_err(|_| *self.challenge_failed.lock().unwrap() = Some(std::time::Instant::now()))?;
        let _ = std::fs::write(&self.jwt_file, &jwt);
        log::info!("lyrics: new access token ({}h)", jwt_seconds_left(&jwt) / 3600);
        *slot = Some(jwt.clone());
        Ok(jwt)
    }
}

const USER_AGENT: &str = concat!("Muziz/", env!("CARGO_PKG_VERSION"), " (+https://github.com/jungchanwan96-gif/muziz)");

/// The stream request's form, without its token.
fn stream_form<'a>(q: &Query) -> Vec<(&'a str, String)> {
    let mut form = vec![("videoId", q.video_id.to_owned())];
    if !q.song.is_empty() {
        form.push(("song", q.song.to_owned()));
    }
    if !q.artist.is_empty() {
        form.push(("artist", q.artist.to_owned()));
    }
    if let Some(d) = q.duration.filter(|d| *d > 0) {
        form.push(("duration", d.to_string()));
    }
    if let Some(a) = q.album {
        form.push(("album", a.to_owned()));
    }
    form.push(("alwaysFetchMetadata", "false".to_owned()));
    form
}

/// Where Better Lyrics is asked: the proxy (its base URL, if any) and whether the API itself
/// is the fallback, or the only source with no proxy.
#[derive(Debug, PartialEq, Eq)]
struct LyricsRoute {
    proxy: Option<String>,
    direct: bool,
}

/// The route from `YTM_LYRICS_SERVER` and `YTM_LYRICS_DIRECT` (`1`, `true` or `on`).
fn lyrics_route(server: Option<&str>, direct: Option<&str>) -> LyricsRoute {
    let direct = direct.map(str::trim).is_some_and(|v| ["1", "true", "on"].iter().any(|on| v.eq_ignore_ascii_case(on)));
    LyricsRoute { proxy: lyrics_proxy(server), direct }
}

fn proxy_retry(direct: bool) -> Duration {
    if direct { PROXY_RETRY_DIRECT } else { PROXY_RETRY_ALONE }
}

/// The lyrics proxy's base URL (ending in `/`), given `YTM_LYRICS_SERVER`'s value: the
/// remote-configured one (falling back to built-in `LYRICS_PROXY`) when unset, none when empty or `off`.
fn lyrics_proxy(var: Option<&str>) -> Option<String> {
    let owned: String;
    let url = match var.map(str::trim) {
        None => {
            let mut urls = crate::source_health::lyrics_urls("better_lyrics_proxy", LYRICS_PROXY);
            if urls.is_empty() {
                return None;
            }
            owned = urls.remove(0);
            owned.as_str()
        }
        Some(v) if v.is_empty() || v.eq_ignore_ascii_case("off") => return None,
        Some(v) => v,
    };
    Some(if url.ends_with('/') { url.to_owned() } else { format!("{url}/") })
}

/// What to do with the lyrics proxy's answer.
#[derive(Debug, PartialEq, Eq)]
enum ProxyAnswer {
    /// The stream.
    Use,
    /// The request itself is bad (400): the API wouldn't take it either.
    Refused,
    /// The proxy couldn't give lyrics (404, 429, 5xx, anything else): ask the API if allowed.
    Fallback,
}

fn proxy_answer(status: reqwest::StatusCode) -> ProxyAnswer {
    if status == reqwest::StatusCode::OK {
        ProxyAnswer::Use
    } else if status == reqwest::StatusCode::BAD_REQUEST {
        ProxyAnswer::Refused
    } else {
        ProxyAnswer::Fallback
    }
}

/// Whether a proxy that answered `status` is left alone for a while: it's not there (404) or
/// broken (5xx). A 429 only limits that one request, so the next song asks again.
fn proxy_down_for(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::NOT_FOUND || status.is_server_error()
}

fn jwt_seconds_left(jwt: &str) -> i64 {
    use base64::Engine;
    let Some(payload) = jwt.split('.').nth(1) else { return 0 };
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')) else {
        return 0;
    };
    let exp = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["exp"].as_i64()).unwrap_or(0);
    let now = crate::unix_secs() as i64;
    exp - now
}

// ------------------------------------------------------------------- provider results

/// Whether a stream is a clean Better Lyrics answer: one with its `metadata` or `done`
/// event, and no `error` event. An error or rate-limit payload also comes back as a 200,
/// and would read as "no lyrics". Only the lyrics cache goes by this; what the stream
/// holds is shown either way.
fn stream_clean(body: &str) -> bool {
    let (mut answered, mut error) = (false, false);
    for line in body.lines() {
        match line.strip_prefix("event:").map(str::trim) {
            Some("metadata" | "done") => answered = true,
            Some("error") => error = true,
            _ => {}
        }
    }
    answered && !error
}

/// Every provider's lyrics out of a complete SSE response (`processStreamData`).
pub fn from_stream(body: &str, q: &Query) -> Vec<Lyrics> {
    let mut out: Vec<Lyrics> = Vec::new();
    let mut dur_ms = q.duration.unwrap_or(0) as i32 * 1000;
    let (mut title, mut artist) = (q.song.to_owned(), q.artist.to_owned());
    for block in body.split("\n\n").flat_map(|b| b.split("\r\n\r\n")) {
        let mut event = "";
        let mut data = String::new();
        for line in block.lines() {
            if let Some(e) = line.strip_prefix("event:") {
                event = e.trim();
            } else if let Some(d) = line.strip_prefix("data:") {
                data.push_str(d.trim());
            }
        }
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
        if event == "metadata" {
            if let Some(d) = v["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).or_else(|| v["duration"].as_f64()) {
                dur_ms = (d * 1000.0) as i32;
            }
            if let Some(s) = v["song"].as_str() {
                title = s.to_owned();
            }
            if let Some(a) = v["artist"].as_str() {
                artist = a.to_owned();
            }
            continue;
        }
        let r = &v["results"];
        let s = |k: &str| r[k].as_str().filter(|s| !s.is_empty());
        let mut push = |p: Provider, lines: Vec<Line>, lang: Option<String>, writers: Vec<String>| {
            if let Some(l) = Lyrics::new(p, lines, lang, writers) {
                out.retain(|o| o.provider != p);
                out.push(l);
            }
        };
        match v["provider"].as_str().unwrap_or_default() {
            "lrclib" => {
                if let Some(t) = s("synced") {
                    push(Provider::LrclibSynced, parse_lrc(t, dur_ms), None, lrc_songwriters(t));
                }
                if let Some(t) = s("plain") {
                    push(Provider::LrclibPlain, parse_plain(t), None, vec![]);
                }
            }
            "kugou" => {
                if let Some(t) = s("lyrics").and_then(|t| serde_json::from_str::<Value>(t).ok()).and_then(|j| j["lyrics"].as_str().map(str::to_owned)) {
                    push(Provider::LegatoSynced, parse_lrc(&t, dur_ms), None, lrc_songwriters(&t));
                }
            }
            "qq" => {
                if let Some(t) = s("lyrics").and_then(|t| serde_json::from_str::<Value>(t).ok()).and_then(|j| j["lyrics"].as_str().map(str::to_owned)) {
                    push(Provider::PortatoRich, parse_qrc(&t, dur_ms, Some((&title, &artist))), None, qrc_songwriters(&t));
                }
            }
            "golyrics" => {
                if let Some(raw) = s("lyrics") {
                    let ttml = serde_json::from_str::<Value>(raw).ok().and_then(|j| j["ttml"].as_str().map(str::to_owned)).unwrap_or_else(|| raw.to_owned());
                    let t = parse_ttml(&ttml, dur_ms);
                    let p = if t.word_synced { Provider::BLyricsRich } else { Provider::BLyricsSynced };
                    push(p, t.lines, t.language, t.songwriters);
                }
            }
            "binimum" => {
                if let Some(raw) = s("lyrics") {
                    let t = parse_ttml(raw, dur_ms);
                    let word = match r["timingType"].as_str() {
                        Some("syllable") => true,
                        Some("line") => false,
                        _ => t.word_synced,
                    };
                    let p = if word { Provider::BinimumRich } else { Provider::BinimumSynced };
                    push(p, t.lines, t.language, t.songwriters);
                }
            }
            _ => {}
        }
    }
    out
}

/// A name for comparing: letters and digits only, in one width and case, with "Slowed
/// Down" and "Speed Up" spelt as the shorter forms other releases use.
fn netease_norm(name: &str) -> String {
    let n: String = name.nfkc().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    n.replace("sloweddown", "slowed").replace("speedup", "spedup")
}

/// A NetEase song's or artist's name and its other names, for comparing.
fn netease_names(v: &Value) -> Vec<String> {
    let other = ["alia", "alias", "tns", "transNames"].into_iter().filter_map(|k| v[k].as_array()).flatten().filter_map(Value::as_str);
    v["name"].as_str().into_iter().chain(other).map(netease_norm).filter(|n| !n.is_empty()).collect()
}

/// Latin letters, accented ones too.
fn latin(s: &str) -> bool {
    s.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_ascii() || matches!(c, '\u{C0}'..='\u{24F}' | '\u{1E00}'..='\u{1EFF}'))
}

/// The title before its translation: "晴天" for "晴天 (Sunny Day)", "孤勇者" for "孤勇者 -
/// Warrior of the Darkness", and for "孤勇者 (《英雄聯盟》主題曲) - Warrior of the Darkness"
/// too, one at a time from the end. Only a title in another script has one, and a bracket
/// or dash naming a version ("(Live)", "- Slowed") isn't a translation. After a dash it's
/// Latin letters alone, as "A - B" can be all of a title.
fn netease_base(title: &str) -> Option<String> {
    const VERSION_WORDS: &[&str] =
        &["live", "remix", "mix", "edit", "slowed", "sped", "speed", "nightcore", "daycore", "reverb", "acoustic", "instrumental", "inst", "version", "ver", "cover", "demo", "karaoke", "remaster", "remastered"];
    // In one width, so "（Ｌｉｖｅ）" reads as "(Live)".
    let t: String = title.nfkc().collect();
    let t = t.trim_end();
    let (base, extra) = match t.rfind(['(', '[']) {
        Some(open) if t.ends_with([')', ']']) => t.split_at(open),
        _ => [" - ", " – ", " — "].into_iter().find_map(|dash| t.rsplit_once(dash)).filter(|(_, extra)| extra.chars().any(char::is_alphabetic) && latin(extra))?,
    };
    let extra = extra.to_lowercase();
    let version = extra.split(|c: char| !c.is_alphanumeric()).any(|w| VERSION_WORDS.contains(&w))
        || ["版", "现场", "現場", "伴奏", "翻唱"].iter().any(|w| extra.contains(w));
    let base = (!version && base.chars().any(char::is_alphabetic) && !latin(base)).then(|| base.trim_end().to_owned())?;
    Some(netease_base(&base).unwrap_or(base))
}

/// The NetEase recordings that are this song, best first: the same title (or the title
/// before its translation, or one of the hit's other names), an artist going by the
/// artist's name, and a length within 4 s. Slowed and sped-up releases say so in their
/// titles, so they only match their own entry. When YouTube writes the artist in another
/// script ("Kenshi Yonezu" for 米津玄師), the title has to match, the length be within a
/// second, and every such hit be by the same artist. A hit with the whole title beats one
/// with the title before its translation. After the best come its other releases: the same
/// name by the same artists, within a second of its length, whether or not NetEase gives
/// them the artist's other name ("Lemon" on the album isn't by "Kenshi Yonezu").
fn netease_matches(hits: &Value, title: &str, artist: &str, duration: u32) -> Vec<u64> {
    struct Hit<'a> {
        shortened: bool,
        // Only another name of it ("Lemon (Live)", also known as "Lemon") is the title.
        aliased: bool,
        delta: u64,
        id: u64,
        length: u64,
        name: String,
        first: &'a str,
        credits: Vec<String>,
    }
    let titles: Vec<String> = std::iter::once(title.to_owned()).chain(netease_base(title)).map(|t| netease_norm(&t)).filter(|t| !t.is_empty()).collect();
    let (artist_latin, artist) = (latin(artist), netease_norm(artist));
    if titles.is_empty() || artist.is_empty() {
        return vec![];
    }
    // Every hit with the title, and which of them are by the artist's name or by length.
    let mut all = Vec::new();
    let mut named = Vec::new();
    let mut by_length = Vec::new();
    for song in hits.as_array().into_iter().flatten() {
        let (Some(id), Some(length)) = (song["id"].as_u64(), song["dt"].as_u64().or_else(|| song["duration"].as_u64())) else { continue };
        let delta = length.abs_diff(u64::from(duration));
        let artists = song["ar"].as_array().or_else(|| song["artists"].as_array()).map(Vec::as_slice).unwrap_or_default();
        let names = netease_names(song);
        if delta > 4000 || !names.iter().any(|n| titles.contains(n)) {
            continue;
        }
        let first = artists.first().and_then(|a| a["name"].as_str()).unwrap_or_default();
        let mut credits: Vec<String> = artists.iter().map(|a| netease_norm(a["name"].as_str().unwrap_or_default())).collect();
        credits.sort();
        let shortened = !names.contains(&titles[0]);
        let name = netease_norm(song["name"].as_str().unwrap_or_default());
        let hit = Hit { shortened, aliased: !titles.contains(&name), delta, id, length, name, first, credits };
        if artists.iter().any(|a| netease_names(a).contains(&artist)) {
            named.push(all.len());
        } else if !first.is_empty() && delta <= 1000 && latin(first) != artist_latin {
            by_length.push(all.len());
        }
        all.push(hit);
    }
    // By length alone, only when every such hit is by one artist.
    let picks = if !named.is_empty() || by_length.windows(2).any(|w| all[w[0]].first != all[w[1]].first) { named } else { by_length };
    let Some(best) = picks.iter().map(|&i| &all[i]).min_by_key(|h| (h.shortened, h.aliased, h.delta, h.id)) else { return vec![] };
    let mut same: Vec<&Hit> = all.iter().filter(|h| h.name == best.name && h.credits == best.credits && h.length.abs_diff(best.length) <= 1000).collect();
    same.sort_by_key(|h| (h.id != best.id, h.delta, h.id));
    same.iter().map(|h| h.id).collect()
}

/// Lines of NetEase's own that aren't lyrics: who holds the rights, and "pure music,
/// enjoy" on instrumentals.
fn netease_notice(t: &str) -> bool {
    t.contains("纯音乐，请欣赏") || split_label(t.trim()).is_some_and(|(label, _)| label.contains("版权"))
}

/// The writers on NetEase's credit lines, which come as JSON (`{"t":0,"c":[{"tx":"作词: "},{"tx":"米津玄師"}]}`)
/// ahead of the timed lines.
fn netease_songwriters(text: &str) -> Vec<String> {
    let credits = text.lines().filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok()).map(|v| {
        v["c"].as_array().into_iter().flatten().filter_map(|c| c["tx"].as_str()).collect::<String>()
    });
    dedup(credits.flat_map(|c| writers_on(&c)).chain(lrc_songwriters(text)).collect())
}

/// A `yrc` time in ms, if a song could have it (up to a day).
fn yrc_ms(s: &str) -> Option<i32> {
    s.trim().parse().ok().filter(|ms| (0..=86_400_000).contains(ms))
}

/// `(start,dur,0)`: a `yrc` word's timing in ms, and what follows it.
fn yrc_stamp(s: &str) -> Option<(i32, i32, &str)> {
    let (inner, after) = s.strip_prefix('(')?.split_once(')')?;
    let mut n = inner.split(',');
    let (Some(start), Some(dur), Some(flag), None) = (n.next().and_then(yrc_ms), n.next().and_then(yrc_ms), n.next(), n.next()) else { return None };
    flag.trim().parse::<i32>().ok()?;
    Some((start, dur, after))
}

/// NetEase's word-timed `yrc`: `[start,dur](start,dur,0)word(start,dur,0)word…` a line, in ms.
fn parse_yrc(text: &str, song_ms: i32) -> Vec<Line> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let Some((head, mut rest)) = raw.trim().strip_prefix('[').and_then(|r| r.split_once(']')) else { continue };
        let Some((Some(start), Some(dur))) = head.split_once(',').map(|(s, d)| (yrc_ms(s), yrc_ms(d))) else { continue };
        let mut parts: Vec<Part> = Vec::new();
        while let Some(c) = rest.chars().next() {
            if let Some((start, dur, after)) = yrc_stamp(rest) {
                parts.push(Part { start, dur, text: String::new(), bg: false });
                rest = after;
            } else {
                if let Some(p) = parts.last_mut() {
                    p.text.push(c);
                }
                rest = &rest[c.len_utf8()..];
            }
        }
        let text = parts.iter().map(|p| p.text.as_str()).collect::<String>().trim().to_owned();
        if text.is_empty() || is_credit_line(&text) || netease_notice(&text) {
            continue;
        }
        lines.push(Line { start, dur, text, parts, ..Default::default() });
    }
    insert_instrumentals(lines, song_ms)
}

/// A line with words to sing.
fn sung(l: &Line) -> bool {
    !l.instrumental && !l.text.trim().is_empty()
}

/// Puts each line of a translation (or with `roman`, a romanization) on the sung line
/// starting nearest it, within 80 ms. A line takes one, and the nearest line gets it.
fn attach_extras(lines: &mut [Line], extras: &[Line], roman: bool) {
    for e in extras {
        let near = lines.iter().enumerate().filter(|(_, l)| sung(l) && l.start.abs_diff(e.start) <= 80).min_by_key(|(_, l)| l.start.abs_diff(e.start));
        let Some(i) = near.map(|(i, _)| i) else { continue };
        let line = &mut lines[i];
        if line.text == e.text {
            continue;
        }
        if roman {
            line.romanization.get_or_insert_with(|| e.text.clone());
        } else if line.translations.is_empty() {
            line.translations.push(("zh-Hans".to_owned(), e.text.clone()));
        }
    }
}

/// NetEase's lyrics in every timing it has: word-timed (`yrc`), by line (`lrc`), or as
/// plain text when its `lrc` has no times. Its translation (`tlyric`, into Chinese) and
/// romanization (`romalrc`) are LRC tracks of their own, stamped like `lrc`'s lines;
/// `ytlrc` and `yromalrc` are the same, stamped like `yrc`'s.
fn netease_lyrics(value: &Value, song_ms: i32) -> Vec<Lyrics> {
    let text = |k: &str| value[k]["lyric"].as_str().unwrap_or_default();
    // The credit lines are JSON; the rest is LRC.
    let lrc_only = |t: &str| t.lines().filter(|l| !l.trim_start().starts_with('{')).collect::<Vec<_>>().join("\n");
    let extra = |k: &str| parse_lrc(&lrc_only(text(k)), song_ms).into_iter().filter(|l| !l.text.trim().is_empty()).collect::<Vec<_>>();
    let writers = netease_songwriters(&format!("{}\n{}", text("lrc"), text("yrc")));
    let mut lines = parse_lrc(&lrc_only(text("lrc")), song_ms);
    lines.retain(|l| !netease_notice(&l.text));
    attach_extras(&mut lines, &extra("tlyric"), false);
    attach_extras(&mut lines, &extra("romalrc"), true);
    let mut out = Vec::new();
    let mut words = parse_yrc(text("yrc"), song_ms);
    attach_extras(&mut words, &extra("ytlrc"), false);
    attach_extras(&mut words, &extra("yromalrc"), true);
    // Without those, a `yrc` line takes the extras of `lrc`'s line with the same words: in
    // order when both have the same lines, else the nearest within a second, as `yrc` is
    // timed a little differently.
    let same = |a: &Line, b: &Line| netease_norm(&a.text) == netease_norm(&b.text);
    let by_line: Vec<&Line> = lines.iter().filter(|l| sung(l)).collect();
    let word_lines: Vec<&mut Line> = words.iter_mut().filter(|l| sung(l)).collect();
    let in_order = by_line.len() == word_lines.len() && by_line.iter().zip(&word_lines).all(|(a, b)| same(a, b));
    for (i, line) in word_lines.into_iter().enumerate() {
        let near = || by_line.iter().copied().filter(|l| same(l, line) && l.start.abs_diff(line.start) <= 1000).min_by_key(|l| l.start.abs_diff(line.start));
        let Some(from) = (if in_order { Some(by_line[i]) } else { near() }) else { continue };
        if line.translations.is_empty() {
            line.translations = from.translations.clone();
        }
        if line.romanization.is_none() {
            line.romanization = from.romanization.clone();
        }
    }
    out.extend(Lyrics::new(Provider::NeteaseWord, words, None, writers.clone()));
    // An untimed `lrc` comes as bare lines, or every line at one time.
    let starts: Vec<i32> = lines.iter().filter(|l| sung(l)).map(|l| l.start).collect();
    if starts.windows(2).any(|w| w[0] != w[1]) || (starts.len() == 1 && starts[0] > 0) {
        out.extend(Lyrics::new(Provider::NeteaseSynced, lines, None, writers));
    } else {
        let plain = if lines.is_empty() { parse_plain(&lrc_only(text("lrc"))) } else { lines.into_iter().map(|l| Line { text: l.text, ..Default::default() }).collect() };
        let meta = |t: &str| t.starts_with('[') && t.ends_with(']');
        let plain: Vec<Line> = plain.into_iter().filter(|l| !meta(l.text.trim()) && !netease_notice(&l.text) && !is_credit_line(&l.text)).collect();
        out.extend(Lyrics::new(Provider::NeteasePlain, plain, None, writers).filter(usable));
    }
    out
}

/// The best of LRCLib's search hits for a song `dur_ms` long.
#[cfg(test)]
fn from_lrclib(hits: &[Value], dur_ms: i32) -> Vec<Lyrics> {
    from_lrclib_filtered(hits, None, dur_ms)
}

/// The best of LRCLib's search hits verifying title, artist, and duration within 3 s.
fn from_lrclib_matched(hits: &[Value], title: &str, artist: &str, dur_ms: i32) -> Vec<Lyrics> {
    from_lrclib_filtered(hits, Some((title, artist)), dur_ms)
}

fn from_lrclib_filtered(hits: &[Value], expected: Option<(&str, &str)>, dur_ms: i32) -> Vec<Lyrics> {
    let off = |h: &Value| h["duration"].as_f64().map_or(i32::MAX, |d| ((d * 1000.0) as i32 - dur_ms).abs());
    let text = |h: &Value, k: &str| h[k].as_str().filter(|t| !t.trim().is_empty()).map(str::to_owned);
    let matches_track = |h: &Value| match expected {
        None => true,
        Some((title, artist)) => match (h["trackName"].as_str(), h["artistName"].as_str()) {
            (Some(ht), Some(ha)) => {
                let ht = strip_leading_artist(ht, ha);
                let tm = match_title(ht, title);
                let am = artists_match(ha, artist);
                tm.is_some() && am.is_some()
            }
            _ => false,
        },
    };
    let max_off = if expected.is_some() { 6000 } else { 3000 };
    let Some(best) = hits
        .iter()
        .filter(|h| h["instrumental"] != true && off(h) <= max_off && matches_track(h))
        .min_by_key(|h| (text(h, "syncedLyrics").is_none(), off(h)))
    else {
        return vec![];
    };
    let mut out = Vec::new();
    if let Some(t) = text(best, "syncedLyrics") {
        out.extend(Lyrics::new(Provider::LrclibSynced, parse_lrc(&t, dur_ms), None, lrc_songwriters(&t)));
    }
    if let Some(t) = text(best, "plainLyrics") {
        out.extend(Lyrics::new(Provider::LrclibPlain, parse_plain(&t), None, vec![]));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpeedEdit {
    Slowed,
    SpedUp,
}

impl SpeedEdit {
    fn from_marker(marker: &str) -> Option<Self> {
        let marker = lrclib_name(&marker.replace('-', " "));
        let marker = marker.split_once('+').filter(|(_, rest)| rest.trim() == "reverb").map_or(marker.as_str(), |(speed, _)| speed);
        match marker.trim() {
            "slowed down" | "slowed" | "super slowed" | "daycore" => Some(Self::Slowed),
            "sped up" | "speed up" | "nightcore" => Some(Self::SpedUp),
            _ => None,
        }
    }

    fn ratio(self, duration: f64, original: f64) -> Option<f64> {
        let ratio = duration / original;
        let range = match self {
            Self::Slowed => 1.02..=2.0,
            Self::SpedUp => 0.5..=0.98,
        };
        range.contains(&ratio).then_some(ratio)
    }
}

/// A speed marker has its own brackets or is set off at one end of the title.
fn original_title(title: &str) -> Option<(String, SpeedEdit)> {
    const BRACKETS: &[(char, char)] = &[
        ('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'),
        ('（', '）'), ('［', '］'), ('｛', '｝'), ('＜', '＞'),
        ('【', '】'), ('「', '」'), ('『', '』'), ('〈', '〉'), ('《', '》'), ('〔', '〕'), ('⟨', '⟩'),
    ];
    for (i, c) in title.char_indices() {
        if let Some((_, close)) = BRACKETS.iter().find(|(open, _)| *open == c)
            && let Some((marker, after)) = title[i + c.len_utf8()..].split_once(*close)
            && let Some(edit) = SpeedEdit::from_marker(marker)
        {
            let original = [title[..i].trim(), after.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
            return (!original.is_empty()).then_some((original, edit));
        }
    }
    for (i, dash) in title.match_indices(['-', '–', '—']) {
        let (lead, tail) = (title[..i].trim(), title[i + dash.len()..].trim());
        if lead.is_empty() || tail.is_empty() {
            continue;
        }
        if let Some(edit) = SpeedEdit::from_marker(lead) {
            return Some((tail.to_owned(), edit));
        }
        if let Some(edit) = SpeedEdit::from_marker(tail) {
            return Some((lead.to_owned(), edit));
        }
    }
    None
}

fn original_lookup(q: &Query<'_>, sources: &[Lyrics]) -> Option<(String, SpeedEdit, f64)> {
    let duration = q.duration.filter(|d| *d > 0)?;
    if q.main_artist.trim().is_empty() || sources.iter().any(|l| l.sync != Sync::None && usable(l)) {
        return None;
    }
    let (title, edit) = original_title(q.bare_song)?;
    Some((title, edit, f64::from(duration)))
}

fn lrclib_name(name: &str) -> String {
    let lower: String = name.nfkc().flat_map(char::to_lowercase).collect();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn from_lrclib_original(hits: &[Value], title: &str, artist: &str, edit: SpeedEdit, duration: f64) -> Option<Lyrics> {
    let (title, artist) = (lrclib_name(title), lrclib_name(artist));
    let candidates: Vec<_> = hits.iter().filter_map(|h| {
        if h["instrumental"] == true || lrclib_name(h["trackName"].as_str()?) != title || lrclib_name(h["artistName"].as_str()?) != artist {
            return None;
        }
        let length = h["duration"].as_f64().filter(|d| *d > 0.0)?;
        let text = h["syncedLyrics"].as_str()?;
        let lines = parse_lrc(text, (length * 1000.0).round() as i32);
        let lyrics = Lyrics::new(Provider::OriginalRetimed, lines, None, lrc_songwriters(text))?;
        (lyrics.sync != Sync::None && usable(&lyrics)).then_some((length, lyrics))
    }).collect();

    // The most uploads within a second of the same length, then the first sheet in that
    // group. Search order breaks a tie between groups.
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let (centre, _) = candidates.iter().rev().max_by_key(|(length, _)| candidates.iter().filter(|(d, _)| near(*length, *d)).count())?;
    let centre = *centre;
    let (length, mut lyrics) = candidates.into_iter().find(|(length, _)| near(centre, *length))?;
    scale_timestamps(&mut lyrics.lines, edit.ratio(duration, length)?);
    Some(lyrics)
}

fn scale_timestamps(lines: &mut [Line], ratio: f64) {
    let scale = |ms: i32| (f64::from(ms) * ratio).round() as i32;
    for line in lines {
        line.start = scale(line.start);
        line.dur = scale(line.dur);
        for part in line.parts.iter_mut().chain(&mut line.timed_roman) {
            part.start = scale(part.start);
            part.dur = scale(part.dur);
        }
    }
}

/// A Unison answer (`unison.ts`): TTML, LRC or plain text.
fn from_unison(data: &Value, video_id: &str, dur_ms: i32) -> Vec<Lyrics> {
    let (Some(format), Some(text)) = (data["format"].as_str(), data["lyrics"].as_str()) else { return vec![] };
    let lyrics = match format {
        "ttml" => {
            let t = parse_ttml(text, dur_ms);
            let p = if t.word_synced { Provider::UnisonRich } else { Provider::UnisonSynced };
            Lyrics::new(p, t.lines, t.language, t.songwriters)
        }
        "lrc" => {
            let p = if data["syncType"] == "richsync" { Provider::UnisonWord } else { Provider::UnisonSynced };
            Lyrics::new(p, parse_lrc(text, dur_ms), data["language"].as_str().map(str::to_owned), lrc_songwriters(text))
        }
        "plain" => Lyrics::new(Provider::UnisonPlain, parse_plain(text), None, vec![]),
        _ => None,
    };
    let s = |v: &Value| v.as_str().filter(|t| !t.trim().is_empty()).map(str::to_owned);
    let sub = &data["submitter"];
    let credit = UnisonCredit {
        video_id: s(&data["videoId"]).unwrap_or_else(|| video_id.to_owned()),
        submitter: s(&sub["displayName"]).zip(s(&sub["keyId"])),
    };
    lyrics.into_iter().map(|l| Lyrics { unison: Some(credit.clone()), ..l }).collect()
}

fn preferred_query_names<'a>(q: &'a Query<'_>) -> Option<(&'a str, &'a str)> {
    let title = if q.bare_song.trim().is_empty() { q.song } else { q.bare_song }.trim();
    let artist = if q.main_artist.trim().is_empty() { q.artist } else { q.main_artist }.trim();
    (!title.is_empty() && !artist.is_empty()).then_some((title, artist))
}

fn json_ms(v: &Value) -> Option<i32> {
    v.as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| (0..=86_400_000).contains(n))
}

/// Accent-folded alphanumeric lowercase key (`"Tăng Duy Tân"` -> `"tangduytan"`), keeping
/// non-Latin scripts intact. Only compare whole strings or whole artist tokens, never substrings.
fn fold_latin(s: &str) -> String {
    s.nfkd()
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            _ => c,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn names_equal(a: &str, b: &str) -> bool {
    let (na, nb) = (netease_norm(a), netease_norm(b));
    if !na.is_empty() && na == nb {
        return true;
    }
    let (fa, fb) = (fold_latin(a), fold_latin(b));
    !fa.is_empty() && fa == fb
}

/// Remove `"Artist - "` leading prefix when a source embeds the artist inside `trackName`.
fn strip_leading_artist<'a>(title: &'a str, artist: &str) -> &'a str {
    for sep in [" - ", " – ", " — "] {
        if let Some((lead, rest)) = title.split_once(sep)
            && !rest.trim().is_empty()
            && artists_match(lead, artist) == Some(true)
        {
            return rest.trim();
        }
    }
    title
}

/// Version keywords inside brackets or after `" - "` that change structure/lyrics/timing.
fn distinct_version_tokens(s: &str) -> Vec<String> {
    const VERSIONS: &[&str] = &[
        "remix", "lofi", "cover", "live", "acoustic", "instrumental", "inst", "karaoke",
        "piano", "slowed", "sped", "speed", "nightcore", "daycore", "reverb", "vip",
        "mashup", "disco", "unplugged", "demo", "edit", "version", "ver", "radio", "extended",
        "mix",
    ];
    let mut extras = Vec::new();
    let mut depth = 0usize;
    let mut buf = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' | '{' | '（' | '［' => {
                if depth == 0 {
                    buf.clear();
                }
                depth += 1;
            }
            ')' | ']' | '}' | '）' | '］' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && !buf.is_empty() {
                    extras.push(std::mem::take(&mut buf));
                }
            }
            _ if depth > 0 => buf.push(c),
            _ => {}
        }
    }
    for sep in [" - ", " – ", " — "] {
        if let Some((_, tail)) = s.rsplit_once(sep) {
            extras.push(tail.to_owned());
        }
    }
    let mut out = Vec::new();
    for seg in extras {
        let cleaned = seg.nfkc().collect::<String>().to_lowercase().replace("lo-fi", "lofi");
        for tok in cleaned.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
            let folded = fold_latin(tok);
            if VERSIONS.contains(&folded.as_str()) {
                out.push(folded);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleMatch {
    Exact,
    Base,
}

fn match_title(hit_title: &str, query_title: &str) -> Option<TitleMatch> {
    if netease_norm(hit_title).is_empty() || netease_norm(query_title).is_empty() {
        return None;
    }
    if names_equal(hit_title, query_title) {
        return Some(TitleMatch::Exact);
    }
    if original_title(hit_title).is_some() != original_title(query_title).is_some() {
        return None;
    }
    if distinct_version_tokens(hit_title) != distinct_version_tokens(query_title) {
        return None;
    }
    let q_base = netease_base(query_title);
    let h_base = netease_base(hit_title);
    if let Some(qb) = &q_base
        && (names_equal(hit_title, qb) || h_base.as_deref().is_some_and(|hb| names_equal(hb, qb)))
    {
        return Some(TitleMatch::Base);
    }
    if let Some(hb) = &h_base
        && names_equal(hb, query_title)
    {
        return Some(TitleMatch::Base);
    }
    let qs = strip_brackets(query_title);
    let hs = strip_brackets(hit_title);
    names_equal(&hs, &qs).then_some(TitleMatch::Base)
}

fn split_artist_tokens(s: &str) -> Vec<String> {
    let cleaned = s.replace('\u{a0}', " ");
    let mut parts = vec![cleaned.as_str()];
    for sep in [" feat. ", " ft. ", " Feat. ", " Ft. ", " x ", " X ", " with ", " and ", " & ", ", ", "/", "|", "×", "、"] {
        parts = parts.into_iter().flat_map(|p| p.split(sep)).collect();
    }
    parts
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whole-string or whole-token artist match (accent-tolerant via `fold_latin`, never substring).
/// Returns `Some(true)` on exact whole-artist equality, `Some(false)` on token overlap.
fn artists_match(hit_artist: &str, query_artist: &str) -> Option<bool> {
    if names_equal(hit_artist, query_artist) {
        return Some(true);
    }
    let q_tokens = split_artist_tokens(query_artist);
    let h_tokens = split_artist_tokens(hit_artist);
    let q_first = q_tokens.first().map(String::as_str).unwrap_or_default();
    if q_first.is_empty() || names_equal(hit_artist, "Various Artists") {
        return None;
    }
    if h_tokens.iter().any(|ht| names_equal(ht, query_artist) || q_tokens.iter().any(|qt| names_equal(ht, qt))) {
        let exact = h_tokens.len() == 1 && names_equal(&h_tokens[0], q_first);
        return Some(exact);
    }
    None
}

/// A LyricsPlus v2 JSON payload: word/syllable-synced (`Word`) or line-synced (`Line`).
fn from_lyricsplus(v: &Value, expected_title: &str, expected_artist: &str, dur_ms: i32) -> Vec<Lyrics> {
    let Some(items) = v["lyrics"].as_array() else { return vec![] };
    let meta = &v["metadata"];
    let (Some(hit_title), Some(hit_artist)) = (meta["title"].as_str(), meta["artist"].as_str()) else {
        return vec![];
    };
    let Some(title_match) = match_title(hit_title, expected_title) else {
        return vec![];
    };
    let Some(exact_artist) = artists_match(hit_artist, expected_artist) else {
        return vec![];
    };
    let meta_ms = meta["totalDuration"].as_str().map(ttml_time).unwrap_or(0);
    // Reject mismatched remixes/edits or fallback wrong songs.
    if dur_ms > 0 && meta_ms > 0 {
        if dur_ms.abs_diff(meta_ms) > 5_000 {
            return vec![];
        }
    } else if title_match != TitleMatch::Exact || !exact_artist {
        return vec![];
    }
    let song_ms = if meta_ms > 0 { meta_ms } else { dur_ms };
    let mut lines = Vec::with_capacity(items.len());
    for item in items {
        let Some(start) = json_ms(&item["time"]) else { continue };
        let dur = json_ms(&item["duration"]).unwrap_or(0);
        let agent = item["element"]["singer"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let mut parts = Vec::new();
        for syl in item["syllabus"].as_array().into_iter().flatten() {
            let Some(p_start) = json_ms(&syl["time"]) else { continue };
            let p_dur = json_ms(&syl["duration"]).unwrap_or(0);
            let p_text = syl["text"].as_str().unwrap_or_default().to_owned();
            if p_text.is_empty() {
                continue;
            }
            let bg = syl["isBackground"].as_bool().unwrap_or(false);
            parts.push(Part { start: p_start, dur: p_dur, text: p_text, bg });
        }
        let text = item["text"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let main: String = parts.iter().filter(|p| !p.bg).map(|p| p.text.as_str()).collect();
                let base = if main.trim().is_empty() {
                    parts.iter().map(|p| p.text.as_str()).collect()
                } else {
                    main
                };
                base.trim().to_owned()
            });
        if text.is_empty() || is_credit_line(&text) {
            continue;
        }
        lines.push(Line { start, dur, text, parts, agent, ..Default::default() });
    }
    if lines.is_empty() {
        return vec![];
    }
    let lines = insert_instrumentals(lines, song_ms);
    let language = meta["language"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let songwriters = dedup(
        meta["songWriters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    );
    let provider = if derive_sync(&lines) == Sync::Word { Provider::LyricsPlusRich } else { Provider::LyricsPlusSynced };
    Lyrics::new(provider, lines, language, songwriters).into_iter().collect()
}

/// Remove `(...)` / `[...]` tags (`"Bắc Bling (Bắc Ninh)"` -> `"Bắc Bling"`).
fn strip_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' | '[' | '（' | '［' => depth += 1,
            ')' | ']' | '）' | '］' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Ranked Apple Music `trackId`s from an iTunes Search `results` array matching title,
/// artist and duration without substring collisions or version drift.
fn itunes_match_ids(results: &Value, title: &str, artist: &str, dur_ms: u32) -> Vec<u64> {
    if netease_norm(title).is_empty() || netease_norm(artist).is_empty() {
        return vec![];
    }
    let mut picks = Vec::new();
    for hit in results.as_array().into_iter().flatten() {
        let Some(id) = hit["trackId"].as_u64() else { continue };
        let Some(hit_title) = hit["trackName"].as_str() else { continue };
        let Some(hit_artist) = hit["artistName"].as_str() else { continue };
        let hit_dur = hit["trackTimeMillis"].as_u64().unwrap_or(0);
        if dur_ms > 0 && hit_dur > 0 && hit_dur.abs_diff(u64::from(dur_ms)) > 6000 {
            continue;
        }
        let Some(title_tier) = match_title(hit_title, title) else { continue };
        let Some(exact_artist) = artists_match(hit_artist, artist) else { continue };
        let exact_title = title_tier == TitleMatch::Exact;
        if (dur_ms == 0 || hit_dur == 0) && (!exact_title || !exact_artist) {
            continue;
        }
        let delta = if dur_ms > 0 && hit_dur > 0 { hit_dur.abs_diff(u64::from(dur_ms)) } else { u64::MAX / 2 };
        picks.push((!exact_title, !exact_artist, delta, id));
    }
    picks.sort();
    picks.into_iter().map(|(_, _, _, id)| id).collect()
}

/// Apple Music TTML returned in Paxsenix's `{"content": "<tt ...>"}` response.
fn from_apple_ttml(v: &Value, dur_ms: i32) -> Vec<Lyrics> {
    let Some(ttml) = v["content"].as_str().filter(|s| !s.trim().is_empty()) else { return vec![] };
    let parsed = parse_ttml(ttml, dur_ms);
    let provider = if parsed.word_synced { Provider::AppleMusicRich } else { Provider::AppleMusicSynced };
    Lyrics::new(provider, parsed.lines, parsed.language, parsed.songwriters).into_iter().collect()
}

/// Lyrics.ovh `{"lyrics": "..."}` plain text response.
fn from_lyrics_ovh(v: &Value) -> Vec<Lyrics> {
    let Some(raw) = v["lyrics"].as_str() else { return vec![] };
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines_iter = normalized.trim().lines();
    // Lyrics.ovh prepends "Paroles de la chanson <title> par <artist>" on some entries.
    let first = lines_iter.clone().next().unwrap_or_default().trim();
    if first.starts_with("Paroles de la chanson ") && first.contains(" par ") {
        lines_iter.next();
    }
    let body: Vec<&str> = lines_iter.collect();
    let cleaned = body.join("\n").trim().to_owned();
    if cleaned.is_empty() {
        return vec![];
    }
    Lyrics::new(Provider::LyricsOvhPlain, parse_plain(&cleaned), None, vec![]).filter(usable).into_iter().collect()
}

// ------------------------------------------------------------------- shared helpers

/// Gaps over this long between sung lines become instrumental lines.
const INSTRUMENTAL_GAP_MS: i32 = 5000;

/// `et`: instrumental lines for long gaps before, between and after the sung lines.
fn insert_instrumentals(mut lines: Vec<Line>, song_ms: i32) -> Vec<Line> {
    if lines.is_empty() {
        return lines;
    }
    // A line that ends before it starts (a TTML line with no `end`, or `end="00:00:00.000"`
    // as on Unison's "Cinderella", #254) runs to the next line, the last to the song's end.
    for i in 0..lines.len() {
        if lines[i].dur < 0 {
            let until = lines.get(i + 1).map_or(song_ms, |n| n.start);
            lines[i].dur = (until - lines[i].start).max(0);
        }
    }
    let gap = |start: i32, dur: i32| Line { start, dur, instrumental: true, ..Default::default() };
    let mut out = Vec::with_capacity(lines.len() + 4);
    if lines[0].start > INSTRUMENTAL_GAP_MS {
        out.push(gap(0, lines[0].start));
    }
    let n = lines.len();
    // The latest end, not the last line's: one with a bad end would otherwise put a
    // break spanning the whole song at the bottom, which the view follows all along.
    let last_end = lines.iter().map(Line::end).max().unwrap_or(0);
    for (i, l) in lines.iter().enumerate() {
        out.push(l.clone());
        if i + 1 < n {
            let end = l.end();
            let f = lines[i + 1].start - end;
            if f > INSTRUMENTAL_GAP_MS {
                out.push(gap(end, f));
            }
        }
    }
    if song_ms - last_end > INSTRUMENTAL_GAP_MS {
        out.push(gap(last_end, song_ms - last_end));
    }
    out
}

// Credit lines ("作词 : …", "Written by: …") that some providers put in the lyrics.
const WRITER_TAGS: &[&str] = &["词", "詞", "作词", "作詞", "曲", "作曲", "词曲", "詞曲", "作词作曲", "作詞作曲", "writtenby", "lyricsby", "composedby", "lyricist", "composer"];
const CREDIT_TAGS: &[&str] = &[
    "编曲", "編曲", "和声", "和聲", "混音", "吉他", "制作人", "製作人", "演唱", "原唱", "翻唱", "后期", "後期", "和音", "录音", "錄音", "策划", "策劃", "伴奏", "美工", "海报", "海報", "旁白", "producedby",
    "arrangedby", "mixing", "mastering", "vocal", "vocals", "guitar", "bass", "drums", "producer", "arranger",
];
const CREDIT_SUFFIXES: &[char] = &['词', '詞', '曲', '声', '聲', '音'];

fn norm_tag(t: &str) -> String {
    t.to_lowercase().split_whitespace().collect()
}

fn is_credit_tag(t: &str) -> bool {
    WRITER_TAGS.contains(&t) || CREDIT_TAGS.contains(&t) || (t.chars().count() <= 4 && t.ends_with(CREDIT_SUFFIXES))
}

fn tag_pieces(n: &str) -> Vec<String> {
    let no_latin: String = n.chars().filter(|c| !c.is_ascii_lowercase()).collect();
    no_latin.split(['/', '&', '、', ',', '，', '・', '·']).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// `X`: a label that only names credits.
fn is_credit_label(t: &str) -> bool {
    let n = norm_tag(t);
    if WRITER_TAGS.contains(&n.as_str()) || CREDIT_TAGS.contains(&n.as_str()) {
        return true;
    }
    let pieces = tag_pieces(&n);
    !pieces.is_empty() && pieces.iter().all(|p| is_credit_tag(p))
}

fn is_writer_label(t: &str) -> bool {
    let n = norm_tag(t);
    WRITER_TAGS.contains(&n.as_str()) || (is_credit_label(t) && tag_pieces(&n).iter().any(|p| WRITER_TAGS.contains(&p.as_str())))
}

fn split_label(t: &str) -> Option<(&str, &str)> {
    let i = t.find([':', '：'])?;
    let sep = t[i..].chars().next()?.len_utf8();
    let (name, rest) = (&t[..i], t[i + sep..].trim_start());
    (!name.is_empty() && !rest.is_empty()).then_some((name, rest))
}

/// `yt`: a "Label: names" credit line rather than a lyric.
fn is_credit_line(t: &str) -> bool {
    split_label(t.trim()).is_some_and(|(name, _)| is_credit_label(name))
}

fn split_names(t: &str) -> Vec<String> {
    t.split(['/', '、', '，', ',']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// `tt`: the writers named on a credit line.
fn writers_on(t: &str) -> Vec<String> {
    match split_label(t.trim()) {
        Some((name, rest)) if is_writer_label(name) => split_names(rest),
        _ => vec![],
    }
}

fn dedup(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let n = n.trim().to_owned();
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

// ------------------------------------------------------------------- LRC

/// `V`: an LRC timestamp (`mm:ss.xx`, `h:mm:ss.xx` or seconds) in ms.
fn lrc_time(t: &str) -> i32 {
    let p: Vec<&str> = t.split(':').collect();
    let s = match p.len() {
        1 => p[0].parse::<f64>().unwrap_or(0.0) * 1000.0,
        2 => p[0].parse::<f64>().unwrap_or(0.0).trunc() * 60_000.0 + p[1].parse::<f64>().unwrap_or(0.0) * 1000.0,
        3 => p[0].parse::<f64>().unwrap_or(0.0).trunc() * 3_600_000.0 + p[1].parse::<f64>().unwrap_or(0.0).trunc() * 60_000.0 + p[2].parse::<f64>().unwrap_or(0.0) * 1000.0,
        _ => 0.0,
    };
    s.round() as i32
}

const LRC_META_TAGS: &[&str] = &["ti", "ar", "al", "au", "lr", "length", "by", "offset", "re", "tool", "ve", "#"];

/// `[mm:ss.xx]` tags: (byte range, time text).
fn line_stamps(s: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    stamps(s, '[', ']')
}

/// `<mm:ss.xx>` word stamps.
fn word_stamps(s: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    stamps(s, '<', '>')
}

fn stamps(s: &str, open: char, close: char) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(o) = s[i..].find(open) {
        let o = i + o;
        let Some(c) = s[o + 1..].find(close) else { break };
        let inner = &s[o + 1..o + 1 + c];
        let is_time = inner.split_once(':').is_some_and(|(m, sec)| {
            !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()) && sec.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|b| b.is_ascii_digit()))
        });
        if is_time {
            out.push((o..o + c + 2, inner));
            i = o + c + 2;
        } else {
            i = o + open.len_utf8();
        }
    }
    out
}

/// Text and stamps alternating, the way JS `split` with a capture group returns them.
fn split_stamps(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = 0;
    for (r, t) in word_stamps(s) {
        out.push(&s[at..r.start]);
        out.push(t);
        at = r.end;
    }
    out.push(&s[at..]);
    out
}

fn remove_ranges(s: &str, ranges: &[(std::ops::Range<usize>, &str)]) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for (r, _) in ranges {
        out.push_str(&s[at..r.start]);
        at = r.end;
    }
    out.push_str(&s[at..]);
    out
}

/// `parseLRC`: line LRC, enhanced (word-by-word) LRC and `[bg: …]` background vocals.
pub fn parse_lrc(text: &str, song_ms: i32) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut meta: HashMap<String, String> = HashMap::new();
    for raw in text.split('\n') {
        let a = raw.trim();
        if let Some(inner) = a.strip_prefix('[').and_then(|r| r.strip_suffix(']'))
            && let Some((tag, val)) = inner.split_once(':')
            && !tag.is_empty()
            && tag.chars().all(|c| c.is_alphanumeric() || c == '_')
            && LRC_META_TAGS.contains(&tag)
        {
            meta.insert(tag.to_owned(), val.to_owned());
            continue;
        }
        let ls = line_stamps(a);
        if ls.is_empty() {
            continue;
        }
        let times: Vec<i32> = ls.iter().map(|(_, t)| lrc_time(t)).collect();
        let (c, u) = (*times.iter().min().unwrap(), *times.iter().max().unwrap());
        let g = remove_ranges(a, &ls).trim().to_owned();
        // `[bg: …]` at the end of the line.
        let (main, bg) = match g.rfind("[bg:") {
            Some(i) if g[i..].trim_end().ends_with(']') => {
                let inner = g[i + 4..].trim_end();
                (g[..i].to_owned(), Some(inner[..inner.len() - 1].to_owned()))
            }
            _ => (g.clone(), None),
        };
        let o = split_stamps(&main);
        // Whitespace-only text between two stamps: the words are spaced by their own segments.
        let spaced = o.iter().enumerate().any(|(e, w)| e % 2 == 0 && e > 0 && e < o.len() - 1 && !w.is_empty() && w.trim().is_empty());
        let mut parts: Vec<Part> = Vec::new();
        let mut prev: Option<i32> = None;
        let mut b = String::new();
        let mut walk = |w: &str, is_bg: bool, parts: &mut Vec<Part>, b: &mut String| {
            for (m, seg) in split_stamps(w).into_iter().enumerate() {
                if m % 2 == 0 {
                    let mut d = seg.to_owned();
                    if spaced {
                        let t = d.trim();
                        d = if t.is_empty() && !d.is_empty() { " ".to_owned() } else { t.to_owned() };
                    }
                    b.push_str(&d);
                    if let Some(last) = parts.last_mut() {
                        last.text.push_str(&d);
                    }
                } else {
                    let d = lrc_time(seg);
                    if let (Some(p), Some(last)) = (prev, parts.last_mut()) {
                        last.dur = d - p;
                    }
                    parts.push(Part { start: d, dur: 0, text: String::new(), bg: is_bg });
                    prev = Some(d);
                }
            }
        };
        walk(&main, false, &mut parts, &mut b);
        if let Some(bg) = &bg {
            walk(bg, true, &mut parts, &mut b);
        }
        let plain: String = remove_ranges(&main, &word_stamps(&main));
        if is_credit_line(&plain) {
            continue;
        }
        lines.push(Line { start: c, dur: u - c, text: b.trim().to_owned(), parts, ..Default::default() });
    }
    let n = lines.len();
    for l in 0..n {
        if l + 1 < n {
            let next_start = lines[l + 1].start;
            let a = &mut lines[l];
            if a.dur == 0 {
                a.dur = (next_start - a.start).max(0);
            }
            if !a.parts.is_empty() {
                let mut c = next_start;
                for f in &a.parts {
                    c = c.max(f.start);
                }
                let last = a.parts.last_mut().unwrap();
                last.dur = (next_start - last.start).max(0);
                a.dur = (c - a.start).max(0);
            }
        } else {
            let a = &mut lines[l];
            let i = song_ms - a.start;
            if a.dur == 0 && i > 0 {
                a.dur = i;
            }
            if let Some(last) = a.parts.last_mut() {
                let u = song_ms - last.start;
                if u > 0 {
                    last.dur = u;
                }
            }
        }
    }
    if let Some(off) = meta.get("offset") {
        let off = parse_lrc_offset_ms(off);
        if off != 0 {
            for a in &mut lines {
                a.start = (a.start - off).max(0);
                for p in &mut a.parts {
                    p.start = (p.start - off).max(0);
                }
            }
        }
    }
    lines
}

/// Parse an LRC `[offset:...]` tag into milliseconds. Standard LRC uses integer milliseconds
/// (`+500`, `-1200`), whereas Better Lyrics' decimal notation (`+0.5`, `-1.25`) uses seconds.
fn parse_lrc_offset_ms(raw: &str) -> i32 {
    let s = raw.trim();
    let Ok(v) = s.parse::<f64>() else { return 0 };
    if !v.is_finite() {
        return 0;
    }
    let ms = if s.contains('.') && v.abs() <= 60.0 { v * 1000.0 } else { v };
    ms.round().clamp(-60_000.0, 60_000.0) as i32
}

fn is_cjk_char(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{3040}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}')
}

fn cjk_ratio(l: &Lyrics) -> f32 {
    let mut alpha = 0u32;
    let mut cjk = 0u32;
    for line in &l.lines {
        if line.instrumental {
            continue;
        }
        for c in line.text.chars() {
            if c.is_alphabetic() {
                alpha += 1;
                if is_cjk_char(c) {
                    cjk += 1;
                }
            }
        }
    }
    if alpha == 0 { 0.0 } else { cjk as f32 / alpha as f32 }
}

fn sung_bounds(l: &Lyrics) -> Option<(i32, i32)> {
    let mut first = i32::MAX;
    let mut last = 0i32;
    for line in &l.lines {
        if line.instrumental || line.text.trim().is_empty() {
            continue;
        }
        first = first.min(line.start);
        last = last.max(line.end().max(line.start));
    }
    (first != i32::MAX).then_some((first, last))
}

/// Detect wrong-artist covers (`"Stay - Shane Thompson"`) or wrong versions
/// (`"Attention (Live|典藏) - Charlie Puth"`) stamped in a provider's opening header line.
fn header_mismatches_query(l: &Lyrics, q: &Query<'_>) -> bool {
    let query_title = if q.bare_song.trim().is_empty() { q.song } else { q.bare_song };
    let query_versions = distinct_version_tokens(query_title);
    for line in l.lines.iter().filter(|x| !x.instrumental && !x.text.trim().is_empty()).take(2) {
        if line.start > 8_000 {
            break;
        }
        let text = line.text.trim();
        for sep in [" - ", " – ", " — "] {
            let Some((head_title, head_artist)) = text.split_once(sep) else { continue };
            let (head_title, head_artist) = (head_title.trim(), head_artist.trim());
            if head_title.is_empty() || head_artist.is_empty() {
                continue;
            }
            let title_same = names_equal(&strip_brackets(head_title), &strip_brackets(query_title))
                || names_equal(&strip_brackets(head_title), &strip_brackets(q.song));
            if !title_same {
                continue;
            }
            if distinct_version_tokens(head_title) != query_versions {
                return true;
            }
            if !q.main_artist.trim().is_empty()
                && artists_match(head_artist, q.artist).is_none()
                && artists_match(head_artist, q.main_artist).is_none()
            {
                return true;
            }
        }
    }
    false
}

/// Filter out clearly mismatched, wrong-script, truncated-snippet, overrun, or timing-outlier
/// synced lyric sources before caching and provider selection.
fn sanitize_sources(sources: &mut Vec<Lyrics>, q: &Query<'_>) {
    if sources.is_empty() {
        return;
    }
    let query_is_latin = latin(q.song) && latin(q.artist) && q.song.chars().any(char::is_alphabetic);
    let has_latin_ref = query_is_latin && sources.iter().any(|l| usable(l) && cjk_ratio(l) < 0.15);
    let song_ms = q.duration.unwrap_or(0) as i32 * 1000;

    // 1. Reject wrong-artist / wrong-version header hits and CJK pollution on Latin tracks.
    sources.retain(|l| {
        if l.is_real_synced() && header_mismatches_query(l, q) {
            log::info!("lyrics sanity: dropped {} (header artist/version mismatch)", l.provider.key());
            return false;
        }
        if has_latin_ref
            && matches!(
                l.provider,
                Provider::PortatoRich
                    | Provider::LegatoSynced
                    | Provider::BinimumRich
                    | Provider::BinimumSynced
                    | Provider::NeteaseWord
                    | Provider::NeteaseSynced
            )
            && cjk_ratio(l) > 0.45
        {
            log::info!("lyrics sanity: dropped {} (CJK mismatch on Latin track)", l.provider.key());
            return false;
        }
        true
    });

    // 2. Reject severely truncated snippets (e.g. 95s cut on a 5-min song) and >22s overruns.
    if song_ms >= 90_000 {
        let full_floor = (f64::from(song_ms) * 0.65) as i32;
        let trunc_floor = (f64::from(song_ms) * 0.55) as i32;
        let has_full_peer = sources
            .iter()
            .filter(|l| l.is_real_synced())
            .filter_map(sung_bounds)
            .any(|(_, last)| last >= full_floor);
        sources.retain(|l| {
            if !l.is_real_synced() {
                return true;
            }
            let Some((_, last)) = sung_bounds(l) else { return true };
            if last > song_ms + 22_000 {
                log::info!("lyrics sanity: dropped {} (overruns song: {}ms > {}ms)", l.provider.key(), last, song_ms);
                return false;
            }
            if last < trunc_floor && (has_full_peer || song_ms - last > 90_000) {
                log::info!("lyrics sanity: dropped {} (truncated snippet: {}ms vs {}ms)", l.provider.key(), last, song_ms);
                return false;
            }
            true
        });
    }

    // 3. Multi-source timing consensus: if >= 2 synced sources agree tightly on start & end,
    // drop any non-Unison synced outlier that disagrees strongly (>4.5s start or >10s end).
    let synced_spans: Vec<(usize, i32, i32)> = sources
        .iter()
        .enumerate()
        .filter(|(_, l)| l.is_real_synced() && usable(l))
        .filter_map(|(i, l)| sung_bounds(l).map(|(a, b)| (i, a, b)))
        .collect();
    if synced_spans.len() >= 3 {
        let mut best_cluster: Vec<(i32, i32)> = Vec::new();
        for &(_, a0, b0) in &synced_spans {
            let group: Vec<(i32, i32)> = synced_spans
                .iter()
                .filter(|&&(_, a, b)| a.abs_diff(a0) <= 3_500 && b.abs_diff(b0) <= 6_000)
                .map(|&(_, a, b)| (a, b))
                .collect();
            if group.len() > best_cluster.len() {
                best_cluster = group;
            }
        }
        if best_cluster.len() >= 2 {
            let mut starts: Vec<i32> = best_cluster.iter().map(|&(a, _)| a).collect();
            let mut ends: Vec<i32> = best_cluster.iter().map(|&(_, b)| b).collect();
            starts.sort_unstable();
            ends.sort_unstable();
            let med_start = starts[starts.len() / 2];
            let med_end = ends[ends.len() / 2];
            sources.retain(|l| {
                if !l.is_real_synced() || l.provider.is_unison() {
                    return true;
                }
                let Some((a, b)) = sung_bounds(l) else { return true };
                if a.abs_diff(med_start) > 4_500 || b.abs_diff(med_end) > 10_000 {
                    log::info!(
                        "lyrics sanity: dropped {} (timing outlier {}..{}ms vs consensus {}..{}ms)",
                        l.provider.key(),
                        a,
                        b,
                        med_start,
                        med_end
                    );
                    return false;
                }
                true
            });
        }
    }

    // Plain-text (`Sync::None`) sources stay cleanly unsynced until real synced lyrics arrive or
    // the user triggers on-demand Metal Whisper AI alignment (`Provider::AiAligned`).
}

/// True if a plain-lyrics line is a bracketed section label like `[Verse 1]`, `[Điệp khúc]`, `(Chorus)`.
fn section_header_kind(raw: &str) -> Option<SectionKind> {
    let t = raw.trim();
    let inner = t
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .or_else(|| t.strip_prefix('(').and_then(|s| s.strip_suffix(')')))
        .map(str::trim)?;
    if inner.is_empty() || inner.len() > 44 {
        return None;
    }
    let folded = fold_latin(inner);
    if folded.starts_with("intro") || folded.starts_with("modau") || folded.starts_with("nhacdau") {
        return Some(SectionKind::Intro);
    }
    if folded.starts_with("outro") || folded.starts_with("ketthuc") || folded.starts_with("coda") {
        return Some(SectionKind::Outro);
    }
    if folded.starts_with("instrumental")
        || folded.starts_with("interlude")
        || folded.starts_with("solo")
        || folded.starts_with("music")
        || folded.starts_with("giannhac")
        || folded.starts_with("nhacdao")
    {
        return Some(SectionKind::Instrumental);
    }
    const HEADERS: &[&str] = &[
        "verse", "chorus", "prechorus", "postchorus", "bridge", "hook", "rap", "refrain",
        "diepkhuc", "doan", "ver", "dk", "melody", "drop", "break", "part", "spoken",
    ];
    if HEADERS.iter().any(|h| folded.starts_with(h)) {
        return Some(if folded.starts_with("bridge") || folded.starts_with("drop") {
            SectionKind::LongBreak
        } else {
            SectionKind::Stanza
        });
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SectionKind {
    Intro,
    Stanza,
    LongBreak,
    Instrumental,
    Outro,
}

/// Spoken-time weight for a sung line: counts words/syllables, CJK/Kana/Hangul characters, and
/// punctuation pauses so longer or slower lines naturally receive proportionally more time.
fn estimate_line_weight(text: &str) -> f64 {
    let mut cjk = 0usize;
    let mut words = 0usize;
    let mut in_word = false;
    let mut extra_syl = 0.0f64;
    let mut word_len = 0usize;
    let mut punct = 0.0f64;
    for ch in text.chars() {
        let code = ch as u32;
        let is_cjk = (0x4E00..=0x9FFF).contains(&code)
            || (0x3040..=0x30FF).contains(&code)
            || (0xAC00..=0xD7AF).contains(&code);
        if is_cjk {
            cjk += 1;
            in_word = false;
            word_len = 0;
        } else if ch.is_alphanumeric() || ch == '\'' || ch == '\u{2019}' {
            if !in_word {
                words += 1;
                in_word = true;
                word_len = 1;
            } else {
                word_len += 1;
                // Multi-syllable Latin/English words take slightly longer than short monosyllables.
                if word_len == 7 || word_len == 11 {
                    extra_syl += 0.45;
                }
            }
        } else {
            in_word = false;
            word_len = 0;
            match ch {
                ',' | ';' | ':' | '、' | '，' => punct += 0.55,
                '.' | '!' | '?' | '…' | '。' | '！' | '？' => punct += 0.85,
                _ => {}
            }
        }
    }
    let spoken = words as f64 + extra_syl + (cjk as f64) * 0.65;
    (spoken + punct).max(2.4)
}

/// Upgrade an unsynced (`Sync::None`) lyric sheet in-place with musical estimated timestamps
/// (`sync = Sync::Line`) using track duration, stanza pauses, intro/outro margins, and
/// syllable/word weighting. Keeps the original `*Plain` provider so `is_estimated() == true`.
pub fn estimate_sync_in_place(lyrics: &mut Lyrics, duration_secs: Option<u32>) {
    if lyrics.sync != Sync::None {
        return;
    }
    enum Item {
        Sung(Line, f64),
        Gap(f64),
    }
    let mut items: Vec<Item> = Vec::with_capacity(lyrics.lines.len());
    let mut explicit_intro = false;
    let mut sung_count = 0usize;
    let mut pending_gap = 0.0f64;

    for raw in std::mem::take(&mut lyrics.lines) {
        let t = raw.text.trim();
        if t.is_empty() || raw.instrumental {
            if sung_count > 0 {
                pending_gap = pending_gap.max(3.6);
            }
            continue;
        }
        if t == "♪" || t == "♫" || t == "..." || t == "…" {
            if sung_count == 0 {
                explicit_intro = true;
            } else {
                pending_gap = pending_gap.max(7.0);
            }
            continue;
        }
        if let Some(kind) = section_header_kind(t) {
            match kind {
                SectionKind::Intro => {
                    if sung_count == 0 {
                        explicit_intro = true;
                    }
                }
                SectionKind::Stanza => {
                    if sung_count > 0 {
                        pending_gap = pending_gap.max(3.6);
                    }
                }
                SectionKind::LongBreak => {
                    if sung_count > 0 {
                        pending_gap = pending_gap.max(5.8);
                    }
                }
                SectionKind::Instrumental => {
                    if sung_count == 0 {
                        explicit_intro = true;
                    } else {
                        pending_gap = pending_gap.max(8.5);
                    }
                }
                SectionKind::Outro => {
                    if sung_count > 0 {
                        pending_gap = pending_gap.max(4.5);
                    }
                }
            }
            continue;
        }
        if pending_gap > 0.0 {
            items.push(Item::Gap(pending_gap));
            pending_gap = 0.0;
        }
        let weight = estimate_line_weight(t);
        sung_count += 1;
        items.push(Item::Sung(Line { text: t.to_owned(), ..raw }, weight));
    }

    if sung_count < 2 {
        // Restore original lines without estimating if there isn't enough text to pace.
        lyrics.lines = items
            .into_iter()
            .filter_map(|it| match it {
                Item::Sung(l, _) => Some(l),
                Item::Gap(_) => None,
            })
            .collect();
        return;
    }

    let total_ms = duration_secs
        .filter(|&d| d >= 20)
        .map(|d| (d as i64 * 1000).min(i32::MAX as i64) as f64)
        .unwrap_or_else(|| (sung_count as f64 * 3_600.0 + 18_000.0).clamp(45_000.0, 420_000.0));

    let base_intro = (total_ms * 0.072).clamp(5_500.0, 17_000.0);
    let intro_ms = (base_intro + if explicit_intro { 3_500.0 } else { 0.0 }).min(total_ms * 0.20);
    let outro_ms = (total_ms * 0.062).clamp(4_000.0, 14_000.0).min(total_ms * 0.16);
    let sing_span = (total_ms - intro_ms - outro_ms).max(8_000.0);

    let total_weight: f64 = items
        .iter()
        .map(|it| match it {
            Item::Sung(_, w) | Item::Gap(w) => *w,
        })
        .sum::<f64>()
        .max(1.0);

    // First pass: proportional durations with gentle clamping per line/gap.
    let mut raw_durs: Vec<(bool, f64)> = Vec::with_capacity(items.len());
    for it in &items {
        match it {
            Item::Sung(_, w) => {
                let d = (sing_span * (*w / total_weight)).clamp(1_000.0, 11_500.0);
                raw_durs.push((true, d));
            }
            Item::Gap(w) => {
                let d = (sing_span * (*w / total_weight)).clamp(700.0, 12_000.0);
                raw_durs.push((false, d));
            }
        }
    }
    let raw_sum: f64 = raw_durs.iter().map(|(_, d)| *d).sum::<f64>().max(1.0);
    let scale = sing_span / raw_sum;

    let mut out: Vec<Line> = Vec::with_capacity(sung_count + 4);
    let intro_i = intro_ms.round() as i32;
    if intro_i >= 5_000 {
        out.push(Line {
            start: 0,
            dur: intro_i,
            instrumental: true,
            ..Default::default()
        });
    }

    let mut cursor = intro_ms;
    for (it, (_, raw_d)) in items.into_iter().zip(raw_durs) {
        let d = (raw_d * scale).max(600.0);
        let start_ms = cursor.round() as i32;
        let dur_ms = d.round() as i32;
        match it {
            Item::Sung(mut line, _) => {
                line.start = start_ms;
                line.dur = dur_ms;
                line.instrumental = false;
                out.push(line);
            }
            Item::Gap(_) => {
                // Show breathing instrumental dots during longer musical breaks between stanzas.
                if dur_ms >= 4_500 {
                    out.push(Line {
                        start: start_ms,
                        dur: dur_ms,
                        instrumental: true,
                        ..Default::default()
                    });
                }
            }
        }
        cursor += d;
    }

    lyrics.lines = out;
    lyrics.sync = Sync::Line;
}

fn lrc_songwriters(text: &str) -> Vec<String> {
    let mut n = Vec::new();
    for s in text.split('\n') {
        let e = s.trim();
        if let Some(inner) = e.strip_prefix('[').and_then(|r| r.strip_suffix(']'))
            && let Some((tag, val)) = inner.split_once(':')
            && (tag == "au" || tag == "lr")
        {
            n.extend(split_names(val));
            continue;
        }
        let ls = line_stamps(e);
        if !ls.is_empty() {
            let o = remove_ranges(e, &ls);
            let o = match o.rfind("[bg:") {
                Some(i) => o[..i].to_owned(),
                None => o,
            };
            n.extend(writers_on(&remove_ranges(&o, &word_stamps(&o))));
        }
    }
    dedup(n)
}

pub fn parse_plain(text: &str) -> Vec<Line> {
    text.split('\n').map(|s| Line { text: s.to_owned(), ..Default::default() }).collect()
}

// ------------------------------------------------------------------- QRC

struct QrcLine {
    time: i32,
    duration: i32,
    text: String,
    syllables: Vec<(String, i32, i32)>,
    agent: Option<String>,
}

struct Singers {
    aliases: HashMap<String, String>,
    next: u32,
    current: Option<String>,
}

fn qrc_content(t: &str) -> String {
    let Some(i) = t.find("LyricContent=\"") else { return t.to_owned() };
    let rest = &t[i + 14..];
    // Up to the closing quote that ends the attribute (`"/>`, `">` or `" name=`).
    let mut end = None;
    for (j, _) in rest.match_indices('"') {
        let after = rest[j + 1..].trim_start();
        if after.starts_with("/>") || after.starts_with('>') || after.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphabetic())) {
            end = Some(j);
            break;
        }
    }
    let Some(end) = end else { return t.to_owned() };
    rest[..end].replace("&quot;", "\"").replace("&amp;", "&")
}

/// `[start,duration]` at the start of a QRC line.
fn qrc_header(t: &str) -> Option<(i32, i32, &str)> {
    let inner = t.strip_prefix('[')?;
    let close = inner.find(']')?;
    let (a, b) = inner[..close].split_once(',')?;
    Some((a.parse().ok()?, b.parse().ok()?, &inner[close + 1..]))
}

/// `lt`: `text(start,duration)` syllables.
fn qrc_syllables(t: &str) -> Vec<(String, i32, i32)> {
    let mut out = Vec::new();
    let mut s = 0;
    let mut i = 0;
    while let Some(o) = t[i..].find('(') {
        let o = i + o;
        let parsed = t[o + 1..].find(')').and_then(|c| {
            let (a, b) = t[o + 1..o + 1 + c].split_once(',')?;
            let ok = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
            (ok(a) && ok(b)).then(|| (a.parse::<i32>().ok(), b.parse::<i32>().ok(), o + 2 + c))
        });
        match parsed {
            Some((Some(a), Some(b), end)) => {
                out.push((t[s..o].to_owned(), a, b));
                s = end;
                i = end;
            }
            _ => i = o + 1,
        }
    }
    out
}

fn assign_singer(name: &str, line: &mut QrcLine, st: &mut Singers) {
    if !st.aliases.contains_key(name) {
        let up = name.to_uppercase();
        let group = up == "合" || up == "ALL" || up == "合唱";
        let id = if group {
            "v1000".to_owned()
        } else {
            let id = format!("v{}", st.next);
            st.next += 1;
            id
        };
        st.aliases.insert(name.to_owned(), id);
    }
    line.agent = st.aliases.get(name).cloned();
}

fn retime(line: &mut QrcLine) {
    if let (Some(f), Some(l)) = (line.syllables.first(), line.syllables.last()) {
        line.time = f.1;
        line.duration = l.1 + l.2 - f.1;
    }
}

/// `jt`: Sørensen–Dice similarity of character bigrams.
fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    if a.len() < 2 || b.len() < 2 {
        return 0.0;
    }
    let mut map: HashMap<(char, char), i32> = HashMap::new();
    for w in a.windows(2) {
        *map.entry((w[0], w[1])).or_default() += 1;
    }
    let mut hits = 0;
    for w in b.windows(2) {
        if let Some(c) = map.get_mut(&(w[0], w[1]))
            && *c > 0
        {
            *c -= 1;
            hits += 1;
        }
    }
    hits as f32 * 2.0 / (a.len() + b.len() - 2) as f32
}

/// `Bt`: keep a QRC line? Drops title/credit lines and pulls "Singer: …" prefixes into agents.
fn keep_qrc_line(t: &mut QrcLine, st: &mut Singers, early: bool, meta: Option<(&str, &str)>) -> bool {
    if t.syllables.is_empty() {
        if let Some(c) = &st.current {
            t.agent = Some(c.clone());
        }
        return true;
    }
    if early {
        if let Some((title, artist)) = meta
            && (!title.is_empty() || !artist.is_empty())
        {
            let b = |p: &str| p.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ('\u{3000}'..='\u{9fff}').contains(c) || ('\u{ac00}'..='\u{d7af}').contains(c)).collect::<String>();
            let (h, tt, r) = (b(&t.text), b(title), b(artist));
            if (!tt.is_empty() && h.contains(&tt) && !r.is_empty() && h.contains(&r))
                || (!tt.is_empty() && h.contains(&tt) && r.is_empty() && h.chars().count() < tt.chars().count() + 15)
                || (!r.is_empty() && h == r)
            {
                return false;
            }
            if similarity(&t.text, &format!("{title} {artist}")) > 0.5 {
                return false;
            }
        }
        if t.syllables.len() > 2 && t.syllables.iter().all(|s| (s.2 - t.syllables[0].2).abs() < 10) {
            return false;
        }
    }
    if let Some(c) = &st.current {
        t.agent = Some(c.clone());
    }
    let mut r = String::new();
    let mut o = 0;
    for p in &t.syllables {
        r.push_str(&p.0);
        o += 1;
        if r.contains(':') || r.contains('：') {
            break;
        }
        if r.chars().count() > 40 {
            return true;
        }
    }
    let colon = r.find([':', '：']);
    let Some(ci) = colon else { return true };
    let name = r[..ci].trim().to_owned();
    let after = &r[ci + r[ci..].chars().next().unwrap().len_utf8()..];
    if name.is_empty() {
        return true;
    }
    if after.trim().is_empty() {
        // "Singer:" on its own.
        if is_credit_label(&name) {
            return false;
        }
        if name.chars().count() <= 30 {
            t.syllables.drain(..o);
            t.text = t.text.get(r.len()..).unwrap_or_default().to_owned();
            assign_singer(&name, t, st);
            st.current = st.aliases.get(&name).cloned();
            retime(t);
        }
        return true;
    }
    if is_credit_label(&name) {
        return false;
    }
    if name.chars().count() > 20 {
        return true;
    }
    let rest = after.trim_start().to_owned();
    let u = o - 1;
    let tail = t.syllables[u].0.find([':', '：']).map(|i| t.syllables[u].0[i..].chars().skip(1).collect::<String>().trim_start().to_owned()).unwrap_or_default();
    if !tail.is_empty() {
        t.syllables[u].0 = tail;
        t.syllables.drain(..u);
    } else {
        t.syllables.drain(..o);
    }
    assign_singer(&name, t, st);
    st.current = st.aliases.get(&name).cloned();
    t.text = rest;
    retime(t);
    true
}

/// `parseQRC`: QQ Music's syllable format.
pub fn parse_qrc(text: &str, song_ms: i32, meta: Option<(&str, &str)>) -> Vec<Line> {
    if text.is_empty() {
        return vec![];
    }
    let content = qrc_content(text);
    let mut r: Vec<QrcLine> = Vec::new();
    let mut st = Singers { aliases: HashMap::new(), next: 1, current: None };
    for a in content.split('\n') {
        let i = a.trim();
        if i.is_empty() || (i.starts_with('[') && i[1..].find(':').is_some_and(|c| c > 0 && i[1..1 + c].chars().all(|ch| ch.is_ascii_alphabetic()))) {
            continue;
        }
        let Some((time, duration, rest)) = qrc_header(i) else { continue };
        let syllables = qrc_syllables(rest);
        let text = syllables.iter().map(|s| s.0.as_str()).collect::<String>();
        let mut g = QrcLine { time, duration, text, syllables, agent: None };
        let early = r.len() < 5;
        if keep_qrc_line(&mut g, &mut st, early, meta) {
            r.push(g);
        }
    }
    if r.is_empty() {
        return vec![];
    }
    let n = r.len();
    let lines = (0..n)
        .map(|i| {
            let a = &r[i];
            let mut parts: Vec<Part> = a.syllables.iter().map(|(t, s, d)| Part { start: *s, dur: *d, text: t.clone(), bg: false }).collect();
            let mut u = a.duration;
            if u == 0 && i + 1 < n {
                u = (r[i + 1].time - a.time).max(0);
            } else if u == 0 {
                u = song_ms - a.time;
            }
            if let Some(f) = parts.last_mut()
                && f.dur == 0
            {
                f.dur = if i + 1 < n { (r[i + 1].time - f.start).max(0) } else { song_ms - f.start };
            }
            Line { start: a.time, dur: u, text: a.text.clone(), parts, agent: a.agent.clone(), ..Default::default() }
        })
        .collect();
    insert_instrumentals(lines, song_ms)
}

fn qrc_songwriters(text: &str) -> Vec<String> {
    let mut n = Vec::new();
    for s in qrc_content(text).split('\n') {
        if let Some((_, _, rest)) = qrc_header(s.trim()) {
            let t: String = qrc_syllables(rest).into_iter().map(|s| s.0).collect();
            n.extend(writers_on(&t));
        }
    }
    dedup(n)
}

// ------------------------------------------------------------------- TTML

pub struct Ttml {
    pub lines: Vec<Line>,
    pub word_synced: bool,
    pub language: Option<String>,
    pub songwriters: Vec<String>,
}

/// `C` (parseTTMLTime): `1.5s` / `2m` / `1h` / `250ms`, or `h:m:s.fff`.
pub fn ttml_time(t: &str) -> i32 {
    let t = t.trim();
    if t.is_empty() {
        return 0;
    }
    for (suffix, mul) in [("ms", 1.0), ("h", 3_600_000.0), ("m", 60_000.0), ("s", 1000.0)] {
        if let Some(n) = t.strip_suffix(suffix)
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            return (n.parse::<f64>().unwrap_or(0.0) * mul).round() as i32;
        }
    }
    let s: Vec<f64> = t.split(':').map(|p| p.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse::<f64>().unwrap_or(0.0)).collect();
    let ms = match s.len() {
        1 => s[0] * 1000.0,
        2 => s[0].trunc() * 60_000.0 + s[1] * 1000.0,
        3 => s[0].trunc() * 3_600_000.0 + s[1].trunc() * 60_000.0 + s[2] * 1000.0,
        _ => 0.0,
    };
    ms.round() as i32
}

/// `At`: declare prefixes the file uses without binding (an XML parser refuses them).
fn bind_prefixes(t: &str) -> String {
    let Some(start) = t.find("<tt") else { return t.to_owned() };
    let Some(len) = t[start..].find('>') else { return t.to_owned() };
    let tag = &t[start..start + len + 1];
    let mut declared: Vec<String> = vec!["xml".into(), "xmlns".into()];
    for (i, _) in tag.match_indices("xmlns:") {
        let name: String = tag[i + 6..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-')).collect();
        declared.push(name);
    }
    let mut used: Vec<String> = Vec::new();
    let bytes: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        // `<prefix:` / `</prefix:` and ` prefix:attr=`
        let at_tag = bytes[i] == '<' || (bytes[i] == '/' && i > 0 && bytes[i - 1] == '<');
        let at_attr = bytes[i].is_whitespace();
        if at_tag || at_attr {
            let mut j = i + 1;
            let mut name = String::new();
            while j < bytes.len() && (bytes[j].is_alphanumeric() || matches!(bytes[j], '_' | '.' | '-')) {
                name.push(bytes[j]);
                j += 1;
            }
            if !name.is_empty() && name.starts_with(|c: char| c.is_ascii_alphabetic()) && j < bytes.len() && bytes[j] == ':' {
                let ok = if at_attr {
                    let mut k = j + 1;
                    while k < bytes.len() && (bytes[k].is_alphanumeric() || matches!(bytes[k], '_' | '.' | '-')) {
                        k += 1;
                    }
                    while k < bytes.len() && bytes[k].is_whitespace() {
                        k += 1;
                    }
                    k < bytes.len() && bytes[k] == '='
                } else {
                    true
                };
                if ok && !used.contains(&name) {
                    used.push(name);
                }
            }
        }
        i += 1;
    }
    let missing: Vec<&String> = used.iter().filter(|u| !declared.contains(u)).collect();
    if missing.is_empty() {
        return t.to_owned();
    }
    let extra: String = missing.iter().map(|m| format!(" xmlns:{m}=\"urn:braccato:unbound:{m}\"")).collect();
    let new_tag = format!("{}{}>", &tag[..tag.len() - 1], extra);
    t.replacen(tag, &new_tag, 1)
}

fn attr<'a>(n: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// `D`: text of a node and its spans.
fn span_text(n: roxmltree::Node) -> String {
    let mut s = String::new();
    for c in n.children() {
        if let Some(t) = c.text().filter(|_| c.is_text()) {
            s.push_str(t);
        } else if c.is_element() && c.tag_name().name() == "span" {
            s.push_str(&span_text(c));
        }
    }
    s
}

/// `U`: a paragraph's (or transliteration's) children as parts and text.
fn ttml_parts(node: roxmltree::Node, line_start: i32) -> (Vec<Part>, String, bool) {
    let mut s = String::new();
    let mut e: Vec<Part> = Vec::new();
    let mut timed = false;
    for u in node.children() {
        let bg = u.is_element() && attr(u, "role") == Some("x-bg");
        let group: Vec<roxmltree::Node> = if bg { u.children().collect() } else { vec![u] };
        for m in group {
            if m.is_text() {
                let t = m.text().unwrap_or_default();
                if t.is_empty() {
                    continue;
                }
                s.push_str(t);
                let start = e.last().map_or(line_start, |p| p.start + p.dur);
                e.push(Part { start, dur: 0, text: t.to_owned(), bg });
            } else if m.is_element() && m.tag_name().name() == "span" {
                let p = span_text(m);
                if p.is_empty() {
                    continue;
                }
                let b = ttml_time(attr(m, "begin").unwrap_or_default());
                let h = ttml_time(attr(m, "end").unwrap_or_default());
                e.push(Part { start: b, dur: h - b, text: p.clone(), bg });
                s.push_str(&p);
                timed = true;
            }
        }
    }
    if !timed {
        e.clear();
    }
    (e, s, timed)
}

/// `parseTTMLContent`: Apple-style TTML with agents, background vocals, and the
/// translations and transliterations in its iTunes metadata.
pub fn parse_ttml(text: &str, song_ms: i32) -> Ttml {
    let empty = |language| Ttml { lines: vec![], word_synced: false, language, songwriters: vec![] };
    let src = bind_prefixes(&text.replace("\\\"", "\""));
    let Ok(doc) = roxmltree::Document::parse_with_options(&src, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }) else {
        return empty(None);
    };
    let tt = doc.root_element();
    if tt.tag_name().name() != "tt" {
        return empty(None);
    }
    let body = tt.children().find(|n| n.tag_name().name() == "body");
    let language = attr(tt, "lang").or_else(|| body.and_then(|b| attr(b, "lang"))).map(str::to_owned);
    let Some(body) = body else { return empty(language) };
    let head_meta = tt.children().find(|n| n.tag_name().name() == "head").and_then(|h| h.children().find(|n| n.tag_name().name() == "metadata"));
    // Agents: people and characters are v1, v2, …; anything else sings for everyone.
    let mut agents: HashMap<String, String> = HashMap::new();
    if let Some(m) = head_meta {
        let mut k = 0;
        for a in m.children().filter(|n| n.tag_name().name() == "agent") {
            let Some(id) = attr(a, "id") else { continue };
            let kind = attr(a, "type").unwrap_or_default();
            if kind == "person" || kind == "character" {
                k += 1;
                agents.insert(id.to_owned(), format!("v{k}"));
            } else {
                agents.insert(id.to_owned(), "v1000".to_owned());
            }
        }
    }
    let ps: Vec<roxmltree::Node> = body.children().filter(|n| n.tag_name().name() == "div").flat_map(|d| d.children().filter(|n| n.tag_name().name() == "p")).collect();
    if ps.is_empty() {
        return empty(language);
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut keys: HashMap<String, Vec<usize>> = HashMap::new();
    let mut word_synced = false;
    for p in ps {
        let Some(begin) = attr(p, "begin") else { continue };
        let start = ttml_time(begin);
        let end = ttml_time(attr(p, "end").unwrap_or_default());
        let (parts, text, timed) = ttml_parts(p, start);
        word_synced |= timed;
        let agent = attr(p, "agent").map(|a| agents.get(a).cloned().unwrap_or_else(|| a.to_owned()));
        if let Some(k) = attr(p, "key") {
            keys.entry(k.to_owned()).or_default().push(lines.len());
        }
        lines.push(Line { start, dur: end - start, text, parts, agent, ..Default::default() });
    }
    // Translations and transliterations, matched to lines by key.
    let meta_root = head_meta.and_then(|m| m.descendants().find(|n| n.tag_name().name() == "iTunesMetadata")).or(head_meta);
    if let Some(m) = meta_root {
        if let Some(ts) = m.descendants().find(|n| n.tag_name().name() == "translations") {
            let default_lang = attr(ts, "lang");
            for t in ts.children().filter(|n| n.tag_name().name() == "translation") {
                let lang = attr(t, "lang").or(default_lang);
                for item in t.children().filter(|n| n.is_element()) {
                    let Some(key) = attr(item, "for").or_else(|| attr(t, "for")) else { continue };
                    let txt = span_text(item);
                    let (Some(lang), false) = (lang, txt.is_empty()) else { continue };
                    for &i in keys.get(key).map(Vec::as_slice).unwrap_or_default() {
                        lines[i].translations.push((lang.to_owned(), txt.clone()));
                    }
                }
            }
        }
        if let Some(ts) = m.descendants().find(|n| n.tag_name().name() == "transliterations") {
            for t in ts.children().filter(|n| n.tag_name().name() == "transliteration") {
                for item in t.children().filter(|n| n.is_element()) {
                    let Some(key) = attr(item, "for") else { continue };
                    for &i in keys.get(key).map(Vec::as_slice).unwrap_or_default() {
                        let (parts, text, _) = ttml_parts(item, lines[i].start);
                        if text.is_empty() {
                            continue;
                        }
                        lines[i].romanization = Some(text);
                        lines[i].timed_roman = parts;
                    }
                }
            }
        }
    }
    let song = attr(body, "dur").map(ttml_time).unwrap_or(song_ms);
    let songwriters = {
        let mut n = Vec::new();
        if let Some(m) = head_meta {
            if let Some(sw) = m.descendants().find(|n| n.tag_name().name() == "songwriters") {
                for w in sw.children().filter(|n| n.tag_name().name() == "songwriter") {
                    n.push(span_text(w));
                }
            }
            for meta in m.children().filter(|n| n.tag_name().name() == "meta") {
                if matches!(attr(meta, "key"), Some("songwriter" | "songwriters"))
                    && let Some(v) = attr(meta, "value")
                {
                    n.push(v.to_owned());
                }
            }
        }
        dedup(n)
    };
    Ttml { lines: insert_instrumentals(lines, song), word_synced, language, songwriters }
}

#[cfg(test)]
mod netease_tests {
    use super::*;
    use serde_json::json;

    fn netease_match(hits: &Value, title: &str, artist: &str, duration: u32) -> Option<u64> {
        netease_matches(hits, title, artist, duration).first().copied()
    }

    #[test]
    fn netease_searches_and_matches_by_the_title_before_its_translation() {
        let found = json!([
            {"name": "孤勇者", "ar": [{"name": "陈奕迅", "alias": ["Eason Chan"]}], "dt": 256000, "id": 1},
            {"name": "孤勇者 (Live)", "ar": [{"name": "陈奕迅", "alias": ["Eason Chan"]}], "dt": 257000, "id": 2}
        ]);
        // YouTube's own title for it has both.
        for title in ["孤勇者 - Warrior of the Darkness", "孤勇者 – Warrior of the Darkness", "孤勇者 (Warrior of the Darkness)", "孤勇者 (《英雄聯盟:雙城之戰》動畫劇集中文主題曲) - Warrior of the Darkness"] {
            assert_eq!(netease_base(title).as_deref(), Some("孤勇者"), "{title}");
            assert_eq!(netease_match(&found, title, "Eason Chan", 256000), Some(1), "{title}");
            // Someone else's of another length isn't this one.
            assert_eq!(netease_match(&found, title, "Someone Else", 258500), None, "{title}");
        }
        // A version, a title in Latin letters, and a dash with more of a title after it stay whole.
        // A number after a dash, or a title in accented Latin letters, too.
        for title in ["孤勇者 - Live", "孤勇者 - Remastered", "Love - Hate", "孤勇者 - 另一条路", "晴天 - 2", "Élan - Part II"] {
            assert_eq!(netease_base(title), None, "{title}");
        }
        // Only a translation comes off: a version before it stays.
        assert_eq!(netease_base("孤勇者 (Live) - Warrior of the Darkness").as_deref(), Some("孤勇者 (Live)"));
        assert_eq!(netease_match(&found, "孤勇者 - Live", "Eason Chan", 257000), Some(2));
        // The whole title beats the title before its translation, a little closer in length.
        let both = json!([
            {"name": "晴天", "ar": [{"name": "周杰伦", "alias": ["Jay Chou"]}], "dt": 180000, "id": 1},
            {"name": "晴天 (Sunny Day)", "ar": [{"name": "周杰伦", "alias": ["Jay Chou"]}], "dt": 180500, "id": 2}
        ]);
        assert_eq!(netease_match(&both, "晴天 (Sunny Day)", "Jay Chou", 180000), Some(2));
    }

    /// The single's lyrics are line by line and the album's word by word: both are asked
    /// for, the closest first. Another artist's, or another length's, isn't.
    #[test]
    fn netease_lists_other_releases_of_the_same_recording() {
        let found = json!([
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 256000, "id": 1},
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 255883, "id": 2},
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 254800, "id": 3},
            {"name": "Lemon (Live)", "alia": ["Lemon"], "ar": [{"name": "米津玄師"}], "dt": 256100, "id": 4}
        ]);
        assert_eq!(netease_matches(&found, "Lemon", "Kenshi Yonezu", 256000), [1, 2]);
        // As NetEase has it: the album's is 1.1 s off YouTube's length, too far to be matched
        // by length alone, but it's the single's other release all the same.
        assert_eq!(netease_matches(&found, "Lemon", "Kenshi Yonezu", 257000), [1, 2]);
        let named = json!([
            {"name": "Lemon", "ar": [{"name": "米津玄師", "alias": ["Kenshi Yonezu"]}], "dt": 256000, "id": 1},
            {"name": "Lemon", "ar": [{"name": "Other", "alias": ["Kenshi Yonezu"]}], "dt": 256000, "id": 2},
            {"name": "Lemon", "ar": [{"name": "米津玄師", "alias": ["Kenshi Yonezu"]}], "dt": 255500, "id": 3},
            // With someone else as well: another recording.
            {"name": "Lemon", "ar": [{"name": "米津玄師", "alias": ["Kenshi Yonezu"]}, {"name": "Other"}], "dt": 256300, "id": 5}
        ]);
        assert_eq!(netease_matches(&named, "Lemon", "Kenshi Yonezu", 256000), [1, 3]);
    }

    #[test]
    fn netease_matches_title_artist_and_recording_length() {
        let found = json!([
            {"name": "Song", "artists": [{"name": "Cover Artist"}], "duration": 180000, "id": 1},
            {"name": "Song (Live)", "artists": [{"name": "Artist"}], "duration": 180000, "id": 2},
            {"name": "Song", "artists": [{"name": "Artist"}], "duration": 189000, "id": 3},
            {"name": "Ｓｏｎｇ", "artists": [{"name": "Artist"}], "duration": 181000, "id": 4}
        ]);
        assert_eq!(netease_match(&found, "Song", "artist", 180000), Some(4));
        assert_eq!(netease_match(&found, "Song", "Al", 180000), None);
    }

    #[test]
    fn netease_slowed_and_sped_up_releases_match_their_own_entry() {
        // NetEase's own search hits for "Apple Vines" by The Autocollants.
        let found = json!([
            {"name": "Apple Vines", "ar": [{"name": "The Autocollants"}], "dt": 159386, "id": 1},
            {"name": "Apple Vines (Slowed Down)", "ar": [{"name": "The Autocollants"}], "dt": 167775, "id": 2},
            {"name": "Apple Vines (Sped Up)", "ar": [{"name": "The Autocollants"}], "dt": 144896, "id": 3}
        ]);
        assert_eq!(netease_match(&found, "Apple Vines (Slowed Down)", "The Autocollants", 167000), Some(2));
        assert_eq!(netease_match(&found, "Apple Vines (Slowed)", "The Autocollants", 168000), Some(2));
        assert_eq!(netease_match(&found, "Apple Vines (Speed Up)", "The Autocollants", 145000), Some(3));
        assert_eq!(netease_match(&found, "Apple Vines", "The Autocollants", 159000), Some(1));
        // Only the original there: a slowed version doesn't take it, even at about its length.
        assert_eq!(netease_match(&json!([found[0]]), "Apple Vines (Slowed Down)", "The Autocollants", 160000), None);
        assert_eq!(netease_match(&json!([found[0]]), "Apple Vines", "The Autocollants", 167775), None);
    }

    #[test]
    fn netease_matches_chinese_names_by_their_other_names() {
        let found = json!([
            {"name": "晴天", "tns": ["Sunny Day"], "ar": [{"name": "周杰伦", "alias": ["Jay Chou"]}], "dt": 269000, "id": 1},
            {"name": "晴天 (Live)", "ar": [{"name": "周杰伦", "alias": ["Jay Chou"]}], "dt": 270000, "id": 2}
        ]);
        assert_eq!(netease_match(&found, "Sunny Day", "Jay Chou", 269500), Some(1));
        assert_eq!(netease_match(&found, "晴天", "周杰伦", 269500), Some(1));
        assert_eq!(netease_match(&found, "晴天 (Sunny Day)", "Jay Chou", 269500), Some(1));
        assert_eq!(netease_match(&found, "晴天 (Live)", "Jay Chou", 270000), Some(2));
        // Someone else's 晴天 of another length isn't this one.
        assert_eq!(netease_match(&found, "晴天", "Someone Else", 271000), None);
    }

    #[test]
    fn netease_matches_an_artist_written_in_another_script_only_by_title_and_length() {
        let found = json!([
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 256000, "id": 1},
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 255883, "id": 2},
            {"name": "Lemon", "ar": [{"name": "Raon"}], "dt": 256400, "id": 3}
        ]);
        assert_eq!(netease_match(&found, "Lemon", "Kenshi Yonezu", 256000), Some(1));
        assert_eq!(netease_match(&found, "Lemon", "Kenshi Yonezu", 258000), None);
        // Two artists in that script with a "Lemon" that long: too close to call.
        let mut two = found.as_array().unwrap().clone();
        two.push(json!({"name": "Lemon", "ar": [{"name": "柠檬乐队"}], "dt": 256100, "id": 4}));
        assert_eq!(netease_match(&json!(two), "Lemon", "Kenshi Yonezu", 256000), None);
    }

    #[test]
    fn netease_keeps_translations_on_their_timestamps_even_if_a_line_is_missing() {
        let document = json!({
            "lrc": {"lyric": "{\"t\":0,\"c\":[{\"tx\":\"作词: \"},{\"tx\":\"Writer\"}]}\n[00:01.00]First\n[00:02.00]Second\n[00:03.00]Third"},
            "tlyric": {"lyric": "[by:someone]\n[00:01.02]第一\n[00:03.00]第三"},
            "romalrc": {"lyric": "[00:02.00]sekando"}
        });
        let got = netease_lyrics(&document, 5000);
        assert_eq!(got.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::NeteaseSynced]);
        let lyrics = &got[0];
        assert_eq!(lyrics.songwriters, ["Writer"]);
        assert_eq!(lyrics.lines.len(), 3);
        assert_eq!(lyrics.lines[0].translations[0], ("zh-Hans".into(), "第一".into()));
        assert!(lyrics.lines[1].translations.is_empty());
        assert_eq!(lyrics.lines[1].romanization.as_deref(), Some("sekando"));
        assert_eq!(lyrics.lines[2].translations[0], ("zh-Hans".into(), "第三".into()));
        // Lyrics without a translation are still lyrics.
        assert_eq!(netease_lyrics(&json!({"lrc": document["lrc"]}), 5000)[0].lines.len(), 3);
    }

    #[test]
    fn netease_word_timed_lines_get_the_line_extras() {
        let document = json!({
            "lrc": {"lyric": "[00:01.00]Hello world\n[00:03.00]版权管理方：Somebody\n[00:04.00]Again"},
            "yrc": {"lyric": "{\"t\":0,\"c\":[{\"tx\":\"作曲: \"},{\"tx\":\"Writer\"}]}\n[0,0](0,0,0) 作词 : Writer\n[1100,1500](1100,600,0)Hello (1700,900,0)world\n[4050,800](4050,800,0)(Again)"},
            "tlyric": {"lyric": "[00:01.00]你好世界\n[00:04.00]再一次"}
        });
        let got = netease_lyrics(&document, 6000);
        assert_eq!(got.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::NeteaseWord, Provider::NeteaseSynced]);
        let words = &got[0];
        assert_eq!(words.sync, Sync::Word);
        assert_eq!(words.songwriters, ["Writer"]);
        let sung: Vec<&Line> = words.lines.iter().filter(|l| !l.instrumental).collect();
        assert_eq!(sung.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello world", "(Again)"]);
        assert_eq!(sung[0].parts.iter().map(|p| (p.start, p.dur, p.text.as_str())).collect::<Vec<_>>(), [(1100, 600, "Hello "), (1700, 900, "world")]);
        assert_eq!(sung[1].translations[0].1, "再一次");
        // The rights holder's line isn't a lyric.
        assert_eq!(got[1].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello world", "Again"]);
    }

    #[test]
    fn netease_untimed_lyrics_are_plain_and_instrumentals_have_none() {
        let plain = netease_lyrics(&json!({"lrc": {"lyric": "[by:someone]\nFirst line\nSecond line"}}), 5000);
        assert_eq!(plain.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::NeteasePlain]);
        assert_eq!(plain[0].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["First line", "Second line"]);
        assert!(netease_lyrics(&json!({"lrc": {"lyric": "[00:00.00] 纯音乐，请欣赏\n"}}), 5000).is_empty());
        assert!(netease_lyrics(&json!({"nolyric": true}), 5000).is_empty());
        // A closing empty stamp doesn't make lines all at one time synced.
        let one_time = netease_lyrics(&json!({"lrc": {"lyric": "[00:00.00]First\n[00:00.00]Second\n[00:30.00]"}}), 40000);
        assert_eq!(one_time.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::NeteasePlain]);
    }

    #[test]
    fn estimate_sync_upgrades_unsynced_lyrics_into_monotonic_karaoke_timeline() {
        let raw = "\
[Verse 1]
Màn dương trôi xé nát bóng tối, một lần nữa tim chia làm đôi
Cứ hy vọng, cứ xoay vòng, lời nói dối em treo đầu môi

[Điệp khúc]
Tình nung nóng, lò vi sóng, bỏ vào cứ quay đi quay lại
Tình ngang trái chờ đợi ai, chỉ còn lại những đêm bi ai";
        let mut l = Lyrics::new(Provider::YoutubePlain, parse_plain(raw), Some("vi".into()), vec![]).unwrap();
        assert_eq!(l.sync, Sync::None);
        assert!(!l.is_estimated());
        assert!(!l.is_real_synced());

        estimate_sync_in_place(&mut l, Some(236));
        assert_eq!(l.sync, Sync::Line);
        assert!(l.is_estimated(), "upgraded plain lyrics must report is_estimated() == true");
        assert!(!l.is_real_synced(), "estimated plain lyrics must NOT masquerade as authoritative synced lyrics");

        // Section headers ([Verse 1], [Điệp khúc]) must be stripped into stanza pauses, leaving 4 sung lines.
        let sung: Vec<&Line> = l.lines.iter().filter(|x| !x.instrumental).collect();
        assert_eq!(sung.len(), 4);
        assert!(l.lines[0].instrumental, "opening intro should include breathing instrumental dots");
        assert!(sung[0].start >= 5_000 && sung[0].start <= 20_000, "first line starts after realistic intro: {}", sung[0].start);

        // Strictly monotonic non-overlapping timestamps finishing cleanly before track end.
        for pair in l.lines.windows(2) {
            assert!(pair[1].start >= pair[0].end() - 2, "lines must not overlap: {:?} vs {:?}", pair[0].end(), pair[1].start);
        }
        assert!(sung.last().unwrap().end() <= 236_000, "last line must finish within song duration");
        // Exporting LRC from estimated lyrics keeps plain text (never writes fake timestamps).
        assert!(!to_lrc(&l, 0).contains("[00:"));
    }

    #[test]
    fn netease_versions_and_artists_in_the_same_script_stay_apart() {
        let found = json!([{"name": "晴天", "ar": [{"name": "周杰伦", "alias": ["Jay Chou"]}], "dt": 269000, "id": 1}]);
        assert_eq!(netease_match(&found, "晴天 (Ｓｌｏｗｅｄ)", "Jay Chou", 269000), None);
        assert_eq!(netease_match(&found, "晴天（现场版）", "Jay Chou", 269000), None);
        let lemon = json!([{"name": "Lemon", "ar": [{"name": "Béatrice"}], "dt": 256000, "id": 1}]);
        assert_eq!(netease_match(&lemon, "Lemon", "Alice", 256000), None);
    }

    #[test]
    fn netease_extras_go_on_one_line_each() {
        let document = json!({
            "lrc": {"lyric": "[00:01.000]Yes\n[00:01.060]No\n[00:03.000]Maybe"},
            "tlyric": {"lyric": "[00:01.000]是"}
        });
        let lines = &netease_lyrics(&document, 5000)[0].lines;
        assert_eq!(lines.iter().map(|l| l.translations.len()).collect::<Vec<_>>(), [1, 0, 0]);
    }

    #[test]
    fn netease_word_timed_lines_take_extras_only_from_the_same_line() {
        let document = json!({
            "lrc": {"lyric": "[00:01.00]A\n[00:02.00]B\n[00:03.00]C"},
            "tlyric": {"lyric": "[00:01.00]甲\n[00:02.00]乙\n[00:03.00]丙"},
            "yrc": {"lyric": "[1000,500](1000,500,0)A\n[3000,500](3000,500,0)C\n[4000,500](4000,500,0)D\n[2147483647,1](2147483647,1,0)x"}
        });
        let words = &netease_lyrics(&document, 6000)[0];
        assert_eq!(words.provider, Provider::NeteaseWord);
        let got: Vec<(&str, Option<&str>)> = words.lines.iter().filter(|l| sung(l)).map(|l| (l.text.as_str(), l.translations.first().map(|t| t.1.as_str()))).collect();
        assert_eq!(got, [("A", Some("甲")), ("C", Some("丙")), ("D", None)]);
        // Its own timed translation comes first.
        let mut own = document.clone();
        own["ytlrc"] = json!({"lyric": "[00:01.00]子"});
        assert_eq!(netease_lyrics(&own, 6000)[0].lines.iter().find(|l| l.text == "A").unwrap().translations[0].1, "子");
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_clean_with_its_events_and_no_error() {
        assert!(stream_clean("event: metadata\ndata: {\"song\":\"a\"}\n\nevent: done\ndata: {}\n\n"));
        assert!(stream_clean("event: done\ndata: {}\n\n"));
        assert!(!stream_clean("event: error\ndata: {\"message\":\"rate limited\"}\n\n"));
        assert!(!stream_clean("event: metadata\ndata: {}\n\nevent: error\ndata: {}\n\n"));
        assert!(!stream_clean(""));
        assert!(!stream_clean("<html>busy</html>"));
    }

    #[test]
    fn the_lyrics_proxy_comes_from_the_environment() {
        assert_eq!(lyrics_proxy(None).as_deref(), Some(LYRICS_PROXY));
        assert_eq!(lyrics_proxy(Some("http://127.0.0.1:8787")).as_deref(), Some("http://127.0.0.1:8787/"));
        assert_eq!(lyrics_proxy(Some(" http://127.0.0.1:8787/ ")).as_deref(), Some("http://127.0.0.1:8787/"));
        for off in ["", "  ", "off", "OFF", " Off "] {
            assert_eq!(lyrics_proxy(Some(off)), None, "{off:?}");
        }
    }

    #[test]
    fn the_api_is_asked_directly_only_when_switched_on() {
        let built_in = Some(LYRICS_PROXY.to_owned());
        assert_eq!(lyrics_route(None, None), LyricsRoute { proxy: built_in.clone(), direct: false });
        for on in ["1", "true", "TRUE", "on", " On "] {
            assert_eq!(lyrics_route(None, Some(on)), LyricsRoute { proxy: built_in.clone(), direct: true }, "{on:?}");
        }
        for not in ["", "0", "false", "off", "yes"] {
            assert!(!lyrics_route(None, Some(not)).direct, "{not:?}");
        }
        // No proxy and no switch: Better Lyrics is skipped. With the switch: the API alone.
        assert_eq!(lyrics_route(Some("off"), None), LyricsRoute { proxy: None, direct: false });
        assert_eq!(lyrics_route(Some("off"), Some("1")), LyricsRoute { proxy: None, direct: true });
        assert_eq!(lyrics_route(Some("http://127.0.0.1:9"), Some("1")), LyricsRoute { proxy: Some("http://127.0.0.1:9/".to_owned()), direct: true });
    }

    #[test]
    fn a_down_proxy_is_skipped_for_less_time_without_the_api_to_go_to() {
        assert_eq!(proxy_retry(true), Duration::from_secs(300));
        assert_eq!(proxy_retry(false), Duration::from_secs(60));
        use reqwest::StatusCode as S;
        // A bad request or a limited one doesn't mark the proxy down, with or without the API.
        for s in [S::BAD_REQUEST, S::TOO_MANY_REQUESTS, S::FORBIDDEN] {
            assert!(!proxy_down_for(s), "{s}");
        }
        assert_eq!(proxy_answer(S::BAD_REQUEST), ProxyAnswer::Refused);
    }

    #[test]
    fn only_a_proxy_stream_is_used_and_a_bad_request_is_not_retried() {
        use reqwest::StatusCode as S;
        assert_eq!(proxy_answer(S::OK), ProxyAnswer::Use);
        assert_eq!(proxy_answer(S::BAD_REQUEST), ProxyAnswer::Refused);
        for s in [S::NOT_FOUND, S::TOO_MANY_REQUESTS, S::BAD_GATEWAY, S::SERVICE_UNAVAILABLE, S::INTERNAL_SERVER_ERROR, S::FORBIDDEN, S::LENGTH_REQUIRED, S::PAYLOAD_TOO_LARGE] {
            assert_eq!(proxy_answer(s), ProxyAnswer::Fallback, "{s}");
        }
        assert!(proxy_down_for(S::NOT_FOUND) && proxy_down_for(S::BAD_GATEWAY) && proxy_down_for(S::SERVICE_UNAVAILABLE));
        assert!(!proxy_down_for(S::TOO_MANY_REQUESTS) && !proxy_down_for(S::OK));
    }

    #[test]
    fn the_stream_form_has_no_token() {
        let q = Query { video_id: "v", song: "s", artist: "", album: Some("al"), duration: Some(200), bare_song: "s", main_artist: "a" };
        let form = stream_form(&q);
        let keys: Vec<_> = form.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, ["videoId", "song", "duration", "album", "alwaysFetchMetadata"]);
    }

    /// The disk cache keeps what `from_stream` parsed, and the API's `spicy` events (lyrics
    /// that may only be kept 30 days from their `fetchedAt`) aren't parsed, so none is ever
    /// kept. If Spicy lyrics are ever read, the disk cache must expire a set holding them at
    /// `fetchedAt + 30 days` (1 day when `fetchedAt` is missing) before this is changed.
    #[test]
    fn spicy_lyrics_are_never_taken_from_the_stream() {
        let q = Query { video_id: "v", song: "s", artist: "a", album: None, duration: Some(200), bare_song: "s", main_artist: "a" };
        let body = "event: provider\ndata: {\"provider\":\"spicy\",\"results\":{\"lyrics\":\"{}\",\"timingType\":\"line\",\"fetchedAt\":1700000000}}\n\nevent: done\ndata: {}\n\n";
        assert!(from_stream(body, &q).is_empty());
    }

    #[test]
    fn an_unclean_stream_still_shows_its_lyrics() {
        let q = Query { video_id: "v", song: "s", artist: "a", album: None, duration: Some(200), bare_song: "s", main_artist: "a" };
        let body = "event: metadata\ndata: {\"song\":\"s\"}\n\nevent: error\ndata: {\"message\":\"kugou failed\"}\n\nevent: provider\ndata: {\"provider\":\"lrclib\",\"results\":{\"plain\":\"one\\ntwo\"}}\n\n";
        assert!(!stream_clean(body));
        assert!(from_stream(body, &q).iter().any(|l| l.provider == Provider::LrclibPlain));
    }

    fn timed(lines: &[(i32, i32, &str, bool)], sync: Sync) -> Lyrics {
        let lines = lines.iter().map(|&(start, dur, text, instrumental)| Line { start, dur, text: text.into(), instrumental, ..Default::default() }).collect();
        Lyrics { lines, sync, provider: Provider::LrclibSynced, language: None, songwriters: vec![], unison: None }
    }

    #[test]
    fn lrc_has_a_timed_line_each_and_clears_the_quiet() {
        let l = timed(
            &[(1500, 2000, " Hello ", false), (3500, 1000, "world", false), (4500, 8000, "", true), (12500, 1000, "again", false), (61_230, 500, "late", false)],
            Sync::Line,
        );
        assert_eq!(to_lrc(&l, 0), "[00:01.50]Hello
[00:03.50]world
[00:04.50]
[00:12.50]again
[00:13.50]
[01:01.23]late
[01:01.73]");
        // Shown 0.5 s later in the app: so in the file; never before the start.
        assert_eq!(to_lrc(&l, 500).lines().next(), Some("[00:02.00]Hello"));
        assert_eq!(to_lrc(&l, -2000).lines().next(), Some("[00:00.00]Hello"));
        // Word-timed lyrics go in by line: what every LRC reader takes.
        assert_eq!(to_lrc(&timed(&[(0, 900, "Hi", false)], Sync::Word), 0), "[00:00.00]Hi
[00:00.90]");
        // Without timing, just the words.
        assert_eq!(to_lrc(&timed(&[(0, 0, "One", false), (0, 0, "Two", false)], Sync::None), 0), "One
Two");
    }

    #[test]
    fn enhanced_lrc_parts() {
        let l = parse_lrc("[00:31.69] <00:31.69> Like <00:35.63>   <00:35.64> the <00:35.69>\n[00:40.00] Next", 60_000);
        assert_eq!(l[0].text, "Like the");
        assert_eq!(l[0].parts[0].start, 31690);
        // Spaced files: word segments are trimmed, spaces get their own parts.
        assert_eq!(l[0].parts[0].text, "Like");
        assert_eq!(l[0].parts[1].text, " ");
        assert_eq!(l[0].parts[0].dur, 3940);
        assert_eq!(l[1].start, 40000);
        // Last line runs to the end of the song.
        assert_eq!(l[1].dur, 20000);
    }

    #[test]
    fn lrc_skips_credits_and_reads_offset() {
        // Better Lyrics decimal seconds (`+0.5` -> 500 ms) AND standard LRC integer milliseconds (`+500` -> 500 ms, `-1200` -> -1200 ms).
        let l = parse_lrc("[offset:+0.5]\n[00:01.00]作词 : 野田洋次郎\n[00:05.00]Hello\n[00:07.00]World", 10_000);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].start, 4500);
        assert_eq!(lrc_songwriters("[00:01.00]作词 : 野田洋次郎\n"), vec!["野田洋次郎"]);

        let l_ms = parse_lrc("[offset:+500]\n[00:05.00]Hello\n[00:07.00]World", 10_000);
        assert_eq!(l_ms[0].start, 4500);
        let l_neg = parse_lrc("[offset:-1200]\n[00:05.00]Hello\n[00:07.00]World", 10_000);
        assert_eq!(l_neg[0].start, 6200);
    }

    #[test]
    fn sanity_validator_drops_wrong_covers_snippets_cjk_and_outliers() {
        let mk = |p: Provider, sync: Sync, first: (i32, &str), last: (i32, &str)| Lyrics {
            lines: vec![
                Line { start: first.0, dur: 2000, text: first.1.into(), ..Default::default() },
                Line { start: last.0, dur: 2000, text: last.1.into(), ..Default::default() },
            ],
            sync,
            provider: p,
            language: None,
            songwriters: vec![],
            unison: None,
        };

        // 1. STAY: drop cover header ("Stay - Shane Thompson") & 5.2s timing outlier (LyricsPlusRich).
        let q_stay = Query {
            video_id: "kTJczUoc26U",
            song: "STAY (Official Video)",
            artist: "The Kid LAROI, Justin Bieber",
            album: None,
            duration: Some(138),
            bare_song: "STAY",
            main_artist: "The Kid LAROI",
        };
        let mut stay_sources = vec![
            mk(Provider::BLyricsRich, Sync::Word, (11_476, "I do the same thing"), (132_664, "Stay")),
            mk(Provider::LyricsPlusRich, Sync::Word, (16_725, "I said now I do"), (127_408, "Stay")),
            mk(Provider::PortatoRich, Sync::Word, (0, "Stay - Shane Thompson"), (121_838, "Stay")),
            mk(Provider::LrclibSynced, Sync::Line, (11_620, "I do the same thing"), (133_050, "Stay")),
        ];
        sanitize_sources(&mut stay_sources, &q_stay);
        let kept: Vec<Provider> = stay_sources.iter().map(|l| l.provider).collect();
        assert_eq!(kept, vec![Provider::BLyricsRich, Provider::LrclibSynced]);

        // 2. Lose Yourself (326s): drop 95.7s truncated BinimumRich snippet.
        let q_em = Query {
            video_id: "xFYQQPAOz7Y",
            song: "Lose Yourself",
            artist: "Eminem",
            album: None,
            duration: Some(326),
            bare_song: "Lose Yourself",
            main_artist: "Eminem",
        };
        let mut em_sources = vec![
            mk(Provider::BinimumRich, Sync::Word, (105, "Look, if you had one shot"), (95_746, "Lose yourself")),
            mk(Provider::PortatoRich, Sync::Word, (32_563, "Look if you had one shot"), (277_914, "You can do anything")),
            mk(Provider::LrclibSynced, Sync::Line, (34_320, "Look"), (280_160, "You can do anything")),
        ];
        sanitize_sources(&mut em_sources, &q_em);
        let kept: Vec<Provider> = em_sources.iter().map(|l| l.provider).collect();
        assert_eq!(kept, vec![Provider::PortatoRich, Provider::LrclibSynced]);

        // 3. Attention (208s): drop CJK wrong song ("陈建骐") & Live version ("Attention (Live|典藏) - Charlie Puth").
        let q_att = Query {
            video_id: "nfs8NYg7yQM",
            song: "Attention",
            artist: "Charlie Puth",
            album: None,
            duration: Some(208),
            bare_song: "Attention",
            main_artist: "Charlie Puth",
        };
        let mut att_sources = vec![
            mk(Provider::BLyricsRich, Sync::Word, (4_164, "Whoa, hmm"), (197_892, "You just want attention")),
            mk(Provider::PortatoRich, Sync::Word, (4_964, "陈建骐 演唱中文歌词"), (219_928, "结束中文")),
            mk(Provider::BinimumSynced, Sync::Line, (2_250, "Attention (Live|典藏) - Charlie Puth"), (221_100, "Attention")),
            mk(Provider::LrclibSynced, Sync::Line, (4_460, "Whoa-oh, hmm"), (198_020, "You just want attention")),
        ];
        sanitize_sources(&mut att_sources, &q_att);
        let kept: Vec<Provider> = att_sources.iter().map(|l| l.provider).collect();
        assert_eq!(kept, vec![Provider::BLyricsRich, Provider::LrclibSynced]);
    }

    #[test]
    fn saved_lyrics_keep_musixmatch_and_skip_unknown_sources() {
        // A song downloaded while Musixmatch was a source keeps its lyrics from there, after
        // every source still asked; one the app doesn't know is skipped, the rest read.
        let line = r#"{"start":1000,"dur":1000,"text":"la","parts":[],"agent":null,"instrumental":false,"translations":[],"romanization":null,"timed_roman":[]}"#;
        let source = |p: &str| format!(r#"{{"lines":[{line}],"sync":"Line","provider":"{p}","language":null,"songwriters":[]}}"#);
        let saved = format!(r#"{{"sources":[{},{},{}]}}"#, source("MusixmatchRich"), source("Gone"), source("LrclibSynced"));
        let set: LyricsSet = serde_json::from_str(&saved).unwrap();
        assert_eq!(set.sources.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::MusixmatchSaved, Provider::LrclibSynced]);
        let order: Vec<_> = Provider::ALL.iter().map(|p| (*p, true)).collect();
        assert_eq!(available(&order, &set), [Provider::LrclibSynced, Provider::MusixmatchSaved]);
        // Rich and synced both kept: the one with words sung is shown.
        let empty = r#"{"lines":[],"sync":"Line","provider":"MusixmatchRich","language":null,"songwriters":[]}"#;
        let both: LyricsSet = serde_json::from_str(&format!(r#"{{"sources":[{empty},{}]}}"#, source("MusixmatchSynced"))).unwrap();
        assert_eq!(both.sources.len(), 1);
        assert!(usable(&both.sources[0]));
        // A pin on either, or the saved lyrics, still holds.
        for k in ["musixmatch-richsync", "musixmatch-synced", "musixmatch-saved"] {
            assert_eq!(Provider::from_pin_key(k), Some(Provider::MusixmatchSaved));
        }
        assert_eq!(Provider::from_key("musixmatch-saved"), None);
        // Musixmatch alone still shows.
        let only: LyricsSet = serde_json::from_str(&format!(r#"{{"sources":[{}]}}"#, source("MusixmatchSynced"))).unwrap();
        assert_eq!(choose(&order, &HashMap::new(), "v", &only), Some(Provider::MusixmatchSaved));
        // And what's saved reads back as it was written.
        let again: LyricsSet = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(again.sources.len(), 2);
    }

    #[test]
    fn qrc_drops_title_and_reads_syllables() {
        let xml = "<Lyric_1 LyricContent=\"[ti:x]\n[0,6350]Song - Artist(0,198)\n[1000,2000]Get(1000,500) (1500,10)Lucky(1510,490)\n\"/>";
        let l = parse_qrc(xml, 3000, Some(("Song", "Artist")));
        let sung: Vec<&Line> = l.iter().filter(|l| !l.instrumental).collect();
        assert_eq!(sung.len(), 1);
        assert_eq!(sung[0].text, "Get Lucky");
        assert_eq!(sung[0].parts[2].start, 1510);
    }

    #[test]
    fn ttml_parts_background_agents_and_extras() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xml:lang="ja"><head><metadata><ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/><iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal"><translations><translation xml:lang="en"><text for="L1">Hello world</text></translation></translations><songwriters><songwriter>野田洋次郎</songwriter></songwriters><transliterations><transliteration xml:lang="ja-Latn"><text for="L1"><span begin="1.0" end="2.0">kon</span> <span begin="2.0" end="3.0">nichiwa</span></text></transliteration></transliterations></iTunesMetadata></metadata></head><body dur="20.0"><div>
<p begin="1.0" end="3.0" itunes:key="L1" ttm:agent="v1"><span begin="1.0" end="1.5">こん</span><span begin="1.5" end="2.0">に</span> <span begin="2.0" end="3.0">ちは</span><span ttm:role="x-bg"><span begin="2.5" end="3.5">(yeah)</span></span></p>
<p begin="10.0" end="11.0" itunes:key="L2" ttm:agent="v2">Line two</p></div></body></tt>"#;
        let t = parse_ttml(xml, 0);
        assert!(t.word_synced);
        assert_eq!(t.language.as_deref(), Some("ja"));
        assert_eq!(t.songwriters, vec!["野田洋次郎"]);
        let l = &t.lines[0];
        assert_eq!(l.text, "こんに ちは(yeah)");
        assert_eq!(l.parts.len(), 5);
        assert_eq!(l.parts[2], Part { start: 2000, dur: 0, text: " ".into(), bg: false });
        assert!(l.parts[4].bg && l.parts[4].start == 2500);
        assert_eq!(l.agent.as_deref(), Some("v1"));
        assert_eq!(l.translations, vec![("en".to_owned(), "Hello world".to_owned())]);
        assert_eq!(l.romanization.as_deref(), Some("kon nichiwa"));
        assert_eq!(l.timed_roman.len(), 3);
        // A gap of more than five seconds becomes an instrumental line.
        assert!(t.lines[1].instrumental && t.lines[1].start == 3000);
        assert_eq!(t.lines[2].agent.as_deref(), Some("v2"));
        assert!(t.lines[2].parts.is_empty());
        assert!(t.lines.last().unwrap().instrumental);
        // Copied, the timed words are joined with the background vocals after them, and
        // the translation, romanization, times and breaks stay out.
        assert_eq!(line_words(l), "こんに ちは (yeah)");
        let lyrics = Lyrics::new(Provider::UnisonRich, t.lines, None, vec![]).unwrap();
        assert_eq!(copy_text(&lyrics), "こんに ちは (yeah)\nLine two");
    }

    #[test]
    fn copied_lines_are_their_text_without_timed_words() {
        let line = |text: &str| Line { start: 1000, dur: 500, text: text.into(), ..Default::default() };
        assert_eq!(line_words(&line("  Hello there ")), "Hello there");
        // Timed words that carry no text (LRC stamps) leave the line's own text.
        let stamped = Line { parts: vec![Part { start: 1000, dur: 0, text: String::new(), bg: false }], ..line("Stamped") };
        assert_eq!(line_words(&stamped), "Stamped");
        // Formatted TTML: the break and indent between two spans is one space, not a new line.
        let part = |text: &str| Part { start: 1000, dur: 100, text: text.into(), bg: false };
        let formatted = Line { parts: vec![part("Hello"), part("\n      "), part("world ")], ..line("Hello world") };
        assert_eq!(line_words(&formatted), "Hello world");
        let break_ = Line { instrumental: true, ..Default::default() };
        let lyrics = Lyrics::new(Provider::LrclibSynced, vec![line("One"), break_, line(""), line("Two")], None, vec![]).unwrap();
        // A blank line between verses stays, as it's shown.
        assert_eq!(copy_text(&lyrics), "One\n\nTwo");
    }

    #[test]
    fn ttml_line_ending_before_it_starts_runs_to_the_next() {
        // Unison's "Cinderella" (#254) ends on an empty line whose end is 0: the break
        // after the last line must come after it, not span the whole song from 0.
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body dur="00:08:00.000"><div>
<p begin="00:07:48.320" end="00:07:54.200"><span begin="00:07:48.320" end="00:07:54.200">rain</span></p>
<p begin="00:07:54.200"><span begin="00:07:54.200" end="00:07:55.000">la</span></p>
<p begin="00:07:56.000" end="00:00:00.000"></p></div></body></tt>"#;
        let lines = parse_ttml(xml, 0).lines;
        assert!(lines.windows(2).all(|w| w[0].start <= w[1].start), "{lines:?}");
        assert!(lines.iter().all(|l| l.dur >= 0), "{lines:?}");
        // (lines[0] is the break before the first line.) A line without an end runs to
        // the next one, and the empty last line to the song's end.
        assert_eq!((lines[2].start, lines[2].dur), (474_200, 1800));
        assert_eq!((lines[3].start, lines[3].dur), (476_000, 4000));
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn break_after_the_last_line_follows_the_latest_end() {
        // The last line ends inside the one before it.
        let line = |start, dur| Line { start, dur, text: "x".into(), ..Default::default() };
        let out = insert_instrumentals(vec![line(1000, 20_000), line(2000, 1000)], 60_000);
        let gap = out.last().unwrap();
        assert!(gap.instrumental && gap.start == 21_000 && gap.dur == 39_000, "{out:?}");
    }

    #[test]
    fn lrclib_picks_the_closest_synced_hit() {
        let hits: Vec<Value> = serde_json::from_value(serde_json::json!([
            { "duration": 200.0, "plainLyrics": "far off" },
            { "duration": 181.0, "plainLyrics": "plain only" },
            { "duration": 182.5, "syncedLyrics": "[00:01.00]synced", "plainLyrics": "synced" },
            { "duration": 180.0, "instrumental": true },
        ]))
        .unwrap();
        let got = from_lrclib(&hits, 180_000);
        assert_eq!(got.iter().map(|l| l.provider).collect::<Vec<_>>(), [Provider::LrclibSynced, Provider::LrclibPlain]);
        assert_eq!(got[0].lines.iter().find(|l| !l.instrumental).unwrap().text, "synced");
        // Nothing within 3 s: nothing, rather than another song's lyrics.
        assert!(from_lrclib(&hits, 120_000).is_empty());
    }

    #[test]
    fn speed_markers_leave_the_original_title() {
        for (title, original, edit) in [
            ("Apple Vines (Slowed Down)", "Apple Vines", SpeedEdit::Slowed),
            ("Song [SLOWED]", "Song", SpeedEdit::Slowed),
            ("Song { Slowed + Reverb }", "Song", SpeedEdit::Slowed),
            ("Song <Super Slowed>", "Song", SpeedEdit::Slowed),
            ("Song ［Sped Up］", "Song", SpeedEdit::SpedUp),
            ("Song 【Speed UP】", "Song", SpeedEdit::SpedUp),
            ("Song (Nightcore)", "Song", SpeedEdit::SpedUp),
            ("Song (Daycore)", "Song", SpeedEdit::Slowed),
            ("NIGHTCORE - Song", "Song", SpeedEdit::SpedUp),
            ("Song — DAYCORE", "Song", SpeedEdit::Slowed),
            ("Song (slowed) (2009 Remaster)", "Song (2009 Remaster)", SpeedEdit::Slowed),
        ] {
            assert_eq!(original_title(title), Some((original.to_owned(), edit)));
        }
        for title in ["Song (Reverb)", "Song (Remix)", "Song (Nightcore Remix)", "Slow", "Nightcore", "Nightcore Love", "(Slowed)"] {
            assert_eq!(original_title(title), None, "{title}");
        }
    }

    #[test]
    fn original_length_comes_from_the_largest_duration_group() {
        let hit = |title, artist, duration: Option<f64>, line| serde_json::json!({
            "trackName": title, "artistName": artist, "duration": duration, "syncedLyrics": line,
        });
        let durations = [174.0, 159.0, 159.36, 159.0, 159.386, 159.0, 159.381, 190.0, 159.0, 159.0];
        // A wrong-title hit within the cluster precedes the first real hit.
        let mut hits = vec![
            hit("Apple Vines (Paused)", "The Autocollants", Some(159.386), "[00:05.00]Wrong title"),
            hit("Apple Vines", "Other Artist", Some(159.0), "[00:05.00]Wrong artist"),
            hit("Apple Vines", "The Autocollants", None, "[00:05.00]No duration"),
        ];
        hits.extend(durations.into_iter().enumerate().map(|(i, duration)| {
            let line = if i == 1 { "[00:10.00]First sheet" } else { "[00:15.00]Other sheet" };
            hit("apple  vines", "THE AUTOCOLLANTS", Some(duration), line)
        }));
        let l = from_lrclib_original(&hits, "Apple Vines", "The Autocollants", SpeedEdit::Slowed, 167.8).unwrap();
        assert_eq!(l.provider, Provider::OriginalRetimed);
        assert_eq!(l.sync, Sync::Line);
        assert_eq!(l.lines[0].text, "First sheet");
        assert_eq!(l.lines[0].start, 10_553);
        assert_eq!(l.lines[0].end(), 167_800);
        // The 190 s outlier would fit this marker, but the original's duration doesn't.
        assert!(from_lrclib_original(&hits, "Apple Vines", "The Autocollants", SpeedEdit::SpedUp, 167.8).is_none());

        // Fractional lengths count together even when each is unique.
        let hits = [130.0, 130.0, 120.5, 120.0, 119.6].map(|d| hit("Song", "Artist", Some(d), "[00:01.00]la"));
        let l = from_lrclib_original(&hits, "Song", "Artist", SpeedEdit::Slowed, 150.0).unwrap();
        assert_eq!(l.lines[0].start, 1245);
    }

    #[test]
    fn speed_ratio_agrees_with_the_marker_and_changes_timing_enough() {
        for (edit, valid, invalid) in [
            (SpeedEdit::Slowed, [102.0, 130.0, 200.0], [80.0, 100.0, 101.9, 200.1]),
            (SpeedEdit::SpedUp, [50.0, 80.0, 98.0], [49.9, 98.1, 100.0, 120.0]),
        ] {
            for d in valid {
                assert_eq!(edit.ratio(d, 100.0), Some(d / 100.0));
            }
            for d in invalid {
                assert_eq!(edit.ratio(d, 100.0), None);
            }
        }
    }

    #[test]
    fn retiming_scales_lines_parts_and_timed_romanisation() {
        let part = |start, dur| Part { start, dur, text: "la".into(), bg: false };
        let mut lines = [
            Line { start: 1001, dur: 499, parts: vec![part(1100, 399)], timed_roman: vec![part(1099, 250)], ..Default::default() },
            Line { start: 1500, dur: 1000, instrumental: true, ..Default::default() },
        ];
        scale_timestamps(&mut lines, 1.2);
        assert_eq!((lines[0].start, lines[0].dur), (1201, 599));
        assert_eq!(lines[0].parts, vec![part(1320, 479)]);
        assert_eq!(lines[0].timed_roman, vec![part(1319, 300)]);
        assert_eq!((lines[1].start, lines[1].dur), (1800, 1200));
    }

    #[test]
    fn original_lookup_requires_a_speed_edit_without_usable_synced_lyrics() {
        let mut q = Query {
            video_id: "v", song: "Song (Slowed)", artist: "Artist", album: None,
            duration: Some(180), bare_song: "Song (Slowed)", main_artist: "Artist",
        };
        let plain = timed(&[(0, 0, "plain", false)], Sync::None);
        let instrumental = timed(&[(1000, 8000, "", true)], Sync::Line);
        assert!(original_lookup(&q, &[plain, instrumental]).is_some());
        for sync in [Sync::Line, Sync::Word] {
            assert!(original_lookup(&q, &[timed(&[(1000, 500, "exact", false)], sync)]).is_none());
        }
        q.bare_song = "Song";
        assert!(original_lookup(&q, &[]).is_none());
        q.bare_song = "Song (Slowed)";
        q.duration = None;
        assert!(original_lookup(&q, &[]).is_none());
    }

    #[test]
    fn ttml_times() {
        assert_eq!(ttml_time("1:02.345"), 62345);
        assert_eq!(ttml_time("12.5s"), 12500);
        assert_eq!(ttml_time("250ms"), 250);
        assert_eq!(ttml_time("01:00:01.000"), 3_601_000);
    }

    #[test]
    fn unison_lyrics_saved_without_a_credit_credit_unison_alone() {
        let lyrics = |provider, unison| Lyrics { lines: vec![], sync: Sync::None, provider, language: None, songwriters: vec![], unison };
        let had = UnisonCredit { video_id: "v".into(), submitter: Some(("boidu".into(), "k".into())) };
        let mut set = LyricsSet { sources: vec![lyrics(Provider::UnisonSynced, None), lyrics(Provider::UnisonPlain, Some(had.clone())), lyrics(Provider::LrclibSynced, None)] };
        set.credit_unison("v");
        assert_eq!(set.sources[0].unison, Some(UnisonCredit { video_id: "v".into(), submitter: None }));
        // One that has its credit keeps it, and other sources get none.
        assert_eq!((set.sources[1].unison.as_ref(), set.sources[2].unison.as_ref()), (Some(&had), None));
    }

    #[test]
    fn unison_credits_the_song_and_submitter() {
        let v: Value = serde_json::from_str(include_str!("testdata/unison-hey-boyyy.json")).unwrap();
        let got = from_unison(&v["data"], "asked", 180_000);
        let c = got[0].unison.as_ref().unwrap();
        assert_eq!(got[0].provider, Provider::UnisonRich);
        assert_eq!(c.song_url(), "https://unison.betterlyrics.org/song/Xk_vH2uOb2c");
        let (name, key) = c.submitter.as_ref().unwrap();
        assert_eq!(name, "boidu");
        assert_eq!(UnisonCredit::submitter_url(key), "https://unison.betterlyrics.org/curator/a80e8e35cf2d400a2d6a52abb66118690f0c81a7bfad4c4a1603d61e85ae6ea2");
        // No submitter or video id: Unison alone, linked to the song asked for.
        let bare = serde_json::json!({ "format": "plain", "lyrics": "la la" });
        let c = from_unison(&bare, "asked", 0)[0].unison.clone().unwrap();
        assert_eq!(c, UnisonCredit { video_id: "asked".into(), submitter: None });
    }

    #[test]
    fn real_stream_parses_every_provider() {
        let Ok(body) = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/research/nandemonaiya.sse")) else { return };
        let q = Query { video_id: "n89SKAymNfA", song: "Nandemonaiya - movie ver.", artist: "RADWIMPS", album: None, duration: Some(343), bare_song: "", main_artist: "" };
        let got = from_stream(&body, &q);
        let keys: Vec<&str> = got.iter().map(|l| l.provider.key()).collect();
        assert!(keys.contains(&"bLyrics-richsynced"), "{keys:?}");
        let bl = got.iter().find(|l| l.provider == Provider::BLyricsRich).unwrap();
        assert_eq!(bl.sync, Sync::Word);
        assert!(bl.lines.iter().any(|l| l.timed_roman.len() > 3));
        assert_eq!(bl.songwriters, vec!["野田洋次郎"]);
    }

    #[test]
    fn lyricsplus_parses_word_and_line_formats_with_backgrounds_and_duration_guard() {
        let word = serde_json::json!({
            "type": "Word",
            "metadata": {
                "title": "ngủ một mình",
                "artist": "HIEUTHUHAI, Negav, Kewtiie",
                "language": "vi",
                "totalDuration": "3:01.132",
                "songWriters": ["Trần Minh Hiếu", "Trần Minh Hiếu", "Kewtiie"]
            },
            "lyrics": [
                {
                    "time": 15750,
                    "duration": 1448,
                    "text": "Hey, Kewtiie (Uh)",
                    "syllabus": [
                        {"time": 15750, "duration": 562, "text": "Hey, "},
                        {"time": 16569, "duration": 629, "text": "Kewtiie "},
                        {"time": 17200, "duration": 300, "text": "(Uh)", "isBackground": true}
                    ],
                    "element": {"singer": "v1"}
                },
                {
                    "time": 24000,
                    "duration": 2000,
                    "text": "Written by: Someone",
                    "element": {"singer": "v1"}
                },
                {
                    "time": 28000,
                    "duration": 1500,
                    "text": "Hãy ở lại",
                    "element": {"singer": "v2"}
                }
            ]
        });
        let got = from_lyricsplus(&word, "Ngủ Một Mình", "HIEUTHUHAI", 181_000);
        assert_eq!(got.len(), 1);
        let l = &got[0];
        assert_eq!(l.provider, Provider::LyricsPlusRich);
        assert_eq!(l.sync, Sync::Word);
        assert_eq!(l.language.as_deref(), Some("vi"));
        assert_eq!(l.songwriters, ["Trần Minh Hiếu", "Kewtiie"]);
        let sung_lines: Vec<&Line> = l.lines.iter().filter(|x| !x.instrumental).collect();
        assert_eq!(sung_lines.len(), 2);
        assert_eq!(sung_lines[0].agent.as_deref(), Some("v1"));
        assert_eq!(sung_lines[0].parts.len(), 3);
        assert!(sung_lines[0].parts[2].bg);
        assert_eq!(sung_lines[1].agent.as_deref(), Some("v2"));
        // Accent-folded artist + non-breaking space matches cleanly.
        let line_only = serde_json::json!({
            "type": "Line",
            "metadata": {"title": "Cắt Đôi Nỗi Sầu", "artist": "Tang Duy Tan,\u{a0}Drum7", "language": "vi", "totalDuration": "3:02.000"},
            "lyrics": [{"time": 6156, "duration": 4433, "text": "Cắt đôi nỗi sầu"}]
        });
        assert_eq!(from_lyricsplus(&line_only, "Cắt Đôi Nỗi Sầu", "Tăng Duy Tân", 182_000)[0].provider, Provider::LyricsPlusSynced);
        // Rejects wrong-song fuzzy hits (e.g., querying "Yêu" returning "Baby Anh Yêu Em").
        let wrong_song = serde_json::json!({
            "type": "Line",
            "metadata": {"title": "Baby Anh Yêu Em", "artist": "Khắc Việt", "totalDuration": "4:23.470"},
            "lyrics": [{"time": 1000, "duration": 2000, "text": "Baby anh yêu em"}]
        });
        assert!(from_lyricsplus(&wrong_song, "Yêu", "Khắc Việt", 270_000).is_empty());
        // Rejects wrong duration (> 8 s) and substring artist false positives.
        assert!(from_lyricsplus(&line_only, "Cắt Đôi Nỗi Sầu", "Tăng Duy Tân", 170_000).is_empty());
        assert!(from_lyricsplus(&line_only, "Cắt Đôi Nỗi Sầu", "Tan", 182_000).is_empty());
    }

    #[test]
    fn itunes_and_lrclib_reject_wrong_versions_substring_artists_and_mismatched_titles() {
        let results = serde_json::json!([
            {"trackId": 100, "trackName": "Bắc Bling (Remix)", "artistName": "Hòa Minzy", "trackTimeMillis": 245000},
            {"trackId": 101, "trackName": "Bắc Bling (Slowed)", "artistName": "Hòa Minzy", "trackTimeMillis": 245000},
            {"trackId": 102, "trackName": "Bắc Bling (Bắc Ninh) (Prod. by Masew)", "artistName": "Hòa Minzy, NSUT Xuân Hinh & Tuấn Cry", "trackTimeMillis": 245340},
            {"trackId": 103, "trackName": "Bắc Bling", "artistName": "Hòa Minzy", "trackTimeMillis": 245100},
            {"trackId": 104, "trackName": "YÊU", "artistName": "Hòa Minzy", "trackTimeMillis": 266000}
        ]);
        // Remix (100) never matches the studio query; exact (103) wins over metadata-embellished (102).
        assert_eq!(itunes_match_ids(&results, "Bắc Bling", "Hòa Minzy", 245000), [103, 102]);
        assert_eq!(itunes_match_ids(&serde_json::json!([results[2]]), "Bắc Bling", "Hòa Minzy", 245000), [102]);
        assert_eq!(itunes_match_ids(&results, "Bắc Bling (Slowed)", "Hòa Minzy", 245000), [101]);
        // Substring artist "MIN" does NOT match "Hòa Minzy".
        assert!(itunes_match_ids(&results, "YÊU", "MIN", 266000).is_empty());
        // Unknown duration requires exact title & exact artist.
        assert_eq!(itunes_match_ids(&results, "Bắc Bling", "Hòa Minzy", 0), [103]);
        // Out-of-range duration (> 6 s) is filtered out.
        assert!(itunes_match_ids(&results, "Bắc Bling", "Hòa Minzy", 230000).is_empty());

        // LRCLib matched query rejects "Vì Yêu Cứ Đâm Đầu" & "YÊU - Disco Version", while accepting "MIN - YÊU".
        let lrc_hits: Vec<Value> = serde_json::from_value(serde_json::json!([
            {"trackName": "Vì Yêu Cứ Đâm Đầu", "artistName": "Min", "duration": 266.0, "syncedLyrics": "[00:01.00]wrong song"},
            {"trackName": "YÊU - Disco Version", "artistName": "MIN", "duration": 266.0, "syncedLyrics": "[00:01.00]wrong mix"},
            {"trackName": "MIN - YÊU", "artistName": "MIN", "duration": 266.2, "syncedLyrics": "[00:01.00]right song"}
        ])).unwrap();
        let got = from_lrclib_matched(&lrc_hits, "Yêu", "MIN", 266_000);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].lines.iter().find(|l| !l.instrumental).unwrap().text, "right song");
    }

    #[test]
    fn apple_ttml_and_lyrics_ovh_parse_cleanly() {
        let ttml = serde_json::json!({
            "content": "<tt xmlns=\"http://www.w3.org/ns/ttml\" xml:lang=\"vi\"><body><div begin=\"1.0s\" end=\"5.0s\"><p begin=\"1.0s\" end=\"3.0s\"><span begin=\"1.0s\" end=\"2.0s\">Xin </span><span begin=\"2.0s\" end=\"3.0s\">chào</span></p></div></body></tt>"
        });
        let apple = from_apple_ttml(&ttml, 10_000);
        assert_eq!(apple.len(), 1);
        assert_eq!(apple[0].provider, Provider::AppleMusicRich);
        assert_eq!(apple[0].lines[0].parts.len(), 2);

        let ovh = serde_json::json!({"lyrics": "Paroles de la chanson Test par Artist\r\nLine one\r\nLine two\r\n"});
        let got = from_lyrics_ovh(&ovh);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].provider, Provider::LyricsOvhPlain);
        assert_eq!(got[0].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Line one", "Line two"]);
        assert!(from_lyrics_ovh(&serde_json::json!({"lyrics": "   \n  "})).is_empty());
    }

    // ------------------------------------------------------------------ live lyrics smoke tests

    fn smoke_lyrics_client() -> Client {
        let dir = std::env::temp_dir().join("muziz-lyrics-smoke");
        let _ = std::fs::create_dir_all(&dir);
        Client::new(crate::proxy::http(), &dir)
    }

    fn blinding_lights_query() -> Query<'static> {
        Query {
            song: "Blinding Lights",
            bare_song: "Blinding Lights",
            artist: "The Weeknd",
            main_artist: "The Weeknd",
            album: Some("After Hours"),
            duration: Some(200),
            video_id: "4NRXx6U8ABQ",
        }
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_1_better_lyrics_proxy() {
        let t0 = std::time::Instant::now();
        let http = crate::proxy::http();
        let url = lyrics_proxy(None).expect("lyrics proxy enabled");
        let resp = http.get(&url).timeout(Duration::from_secs(8)).send().await.expect("proxy reachable");
        assert!(resp.status().is_success(), "proxy HTTP {}", resp.status());
        eprintln!("[OK] Better Lyrics Proxy: HTTP {} ({} ms)", resp.status(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_2_unison() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let got = client.fetch_unison(&blinding_lights_query()).await.expect("Unison request succeeded");
        eprintln!("[OK] Unison: {} variants ({} ms)", got.len(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_3_lyricsplus() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let got = client.fetch_lyricsplus(&blinding_lights_query()).await.expect("LyricsPlus request succeeded");
        assert!(!got.is_empty(), "LyricsPlus returned 0 variants for Blinding Lights");
        eprintln!("[OK] LyricsPlus: {} variants, {} lines ({} ms)", got.len(), got[0].lines.len(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_4_paxsenix_apple() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let got = client.fetch_apple_music(&blinding_lights_query()).await.expect("Paxsenix Apple request succeeded");
        assert!(!got.is_empty(), "Paxsenix Apple returned 0 variants for Blinding Lights");
        eprintln!("[OK] Paxsenix Apple: {} variants, {} lines ({} ms)", got.len(), got[0].lines.len(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_5_lrclib() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let us = client.fetch_lrclib(&blinding_lights_query()).await.expect("LRCLIB US-UK succeeded");
        assert!(!us.is_empty(), "LRCLIB returned 0 results for Blinding Lights");
        let vn_q = Query {
            song: "Nơi Này Có Anh",
            bare_song: "Nơi Này Có Anh",
            artist: "Sơn Tùng M-TP",
            main_artist: "Sơn Tùng M-TP",
            album: None,
            duration: Some(261),
            video_id: "FN7ALfpGxiI",
        };
        let vn = client.fetch_lrclib(&vn_q).await.expect("LRCLIB VN succeeded");
        assert!(!vn.is_empty(), "LRCLIB returned 0 results for Nơi Này Có Anh");
        eprintln!("[OK] LRCLIB: US={} lines, VN={} lines ({} ms)", us[0].lines.len(), vn[0].lines.len(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_6_netease() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let vn_q = Query {
            song: "Nơi Này Có Anh",
            bare_song: "Nơi Này Có Anh",
            artist: "Sơn Tùng M-TP",
            main_artist: "Sơn Tùng M-TP",
            album: None,
            duration: Some(261),
            video_id: "FN7ALfpGxiI",
        };
        let got = client.fetch_netease(&vn_q).await.expect("NetEase request succeeded");
        eprintln!("[OK] NetEase Cloud: {} variants ({} ms)", got.len(), t0.elapsed().as_millis());
    }

    #[tokio::test]
    #[ignore]
    async fn smoke_lyrics_7_lyrics_ovh() {
        let t0 = std::time::Instant::now();
        let client = smoke_lyrics_client();
        let got = client.fetch_lyrics_ovh(&blinding_lights_query()).await.expect("Lyrics.ovh request succeeded");
        assert!(!got.is_empty(), "Lyrics.ovh returned 0 variants for Blinding Lights");
        eprintln!("[OK] Lyrics.ovh: {} lines ({} ms)", got[0].lines.len(), t0.elapsed().as_millis());
    }
}
