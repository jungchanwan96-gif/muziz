//! Remote hot-update configuration (`config/sources.json`) and runtime Circuit Breaker
//! shared across all integrated music & lyrics providers.
//!
//! - Embedded `config/sources.json` guarantees zero-latency offline startup.
//! - On launch (at most once every 24h), Muziz silently refreshes `sources.json` from GitHub,
//!   validating schema & strict `https://` URLs before applying so broken/migrated lyrics or
//!   music endpoints can be switched or disabled remotely without rebuilding the app.
//! - Runtime Circuit Breaker isolates failing/timing-out providers for a cooldown window
//!   (default 3 consecutive failures -> 15 min cooldown) with automatic half-open recovery.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

const EMBEDDED_JSON: &str = include_str!("../config/sources.json");
const REMOTE_URL: &str = "https://raw.githubusercontent.com/jungchanwan96-gif/muziz/main/config/sources.json";
const CACHE_FILE: &str = "sources_config.json";
const REFRESH_INTERVAL: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BreakerConfig {
    #[serde(default = "default_threshold")]
    pub failure_threshold: u32,
    #[serde(default = "default_cooldown")]
    pub cooldown_secs: u64,
}

fn default_threshold() -> u32 {
    3
}

fn default_cooldown() -> u64 {
    900
}

impl Default for BreakerConfig {
    fn default() -> Self {
        Self { failure_threshold: default_threshold(), cooldown_secs: default_cooldown() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicSourceEntry {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for MusicSourceEntry {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricsSourceEntry {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub url: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourcesConfig {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub circuit_breaker: BreakerConfig,
    #[serde(default)]
    pub music: HashMap<String, MusicSourceEntry>,
    #[serde(default)]
    pub lyrics: HashMap<String, LyricsSourceEntry>,
}

fn default_schema() -> u32 {
    1
}

impl SourcesConfig {
    fn embedded() -> Self {
        serde_json::from_str(EMBEDDED_JSON).expect("embedded config/sources.json must be valid JSON")
    }

    /// Strict security & integrity check for any cached or remote `sources.json`:
    /// only `schema_version == 1` and `https://` URLs without whitespace/control characters pass.
    pub fn parse_and_validate(raw: &str) -> Result<Self, String> {
        let cfg: Self = serde_json::from_str(raw).map_err(|e| format!("invalid json: {e}"))?;
        if cfg.schema_version != 1 {
            return Err(format!("unsupported schema_version {}", cfg.schema_version));
        }
        if cfg.circuit_breaker.failure_threshold == 0 || cfg.circuit_breaker.cooldown_secs < 30 {
            return Err("invalid circuit_breaker bounds".into());
        }
        let valid_https = |u: &str| {
            let t = u.trim();
            t.starts_with("https://") && t.len() <= 256 && !t.chars().any(char::is_whitespace) && reqwest::Url::parse(t).is_ok()
        };
        for (name, entry) in &cfg.lyrics {
            if !valid_https(&entry.url) {
                return Err(format!("lyrics.{name}.url must be a valid https URL"));
            }
            for (idx, m) in entry.mirrors.iter().enumerate() {
                if !valid_https(m) {
                    return Err(format!("lyrics.{name}.mirrors[{idx}] must be a valid https URL"));
                }
            }
        }
        Ok(cfg)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BreakerState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

static CONFIG: OnceLock<RwLock<SourcesConfig>> = OnceLock::new();
static BREAKERS: OnceLock<Mutex<HashMap<String, BreakerState>>> = OnceLock::new();

fn config_lock() -> &'static RwLock<SourcesConfig> {
    CONFIG.get_or_init(|| RwLock::new(SourcesConfig::embedded()))
}

fn breakers_lock() -> &'static Mutex<HashMap<String, BreakerState>> {
    BREAKERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load any previously cached `sources_config.json` immediately and schedule a silent background
/// refresh from GitHub if the cache is missing or older than 24 hours.
pub fn init_and_refresh(http: reqwest::Client, data_dir: PathBuf, rt: &tokio::runtime::Handle) {
    let cache_path = data_dir.join(CACHE_FILE);
    if let Ok(raw) = std::fs::read_to_string(&cache_path)
        && let Ok(cfg) = SourcesConfig::parse_and_validate(&raw)
        && let Ok(mut guard) = config_lock().write()
    {
        *guard = cfg;
    }

    if std::env::var_os("YTM_SMOKE").is_some() || std::env::var_os("YTM_OFFLINE").is_some() {
        return;
    }
    let stale = cache_is_stale(&cache_path, REFRESH_INTERVAL);
    if !stale {
        return;
    }

    let url = std::env::var("MUZIZ_SOURCES_URL").ok().filter(|u| u.starts_with("https://")).unwrap_or_else(|| REMOTE_URL.to_owned());
    rt.spawn(async move {
        let resp = match http
            .get(&url)
            .header(reqwest::header::USER_AGENT, concat!("Muziz/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                log::debug!("sources config refresh HTTP {}", r.status());
                return;
            }
            Err(e) => {
                log::debug!("sources config refresh skipped: {e}");
                return;
            }
        };
        let Ok(body) = resp.text().await else { return };
        match SourcesConfig::parse_and_validate(&body) {
            Ok(cfg) => {
                log::info!("sources config refreshed (updated_at={})", cfg.updated_at);
                if let Ok(mut guard) = config_lock().write() {
                    *guard = cfg;
                }
                let tmp = cache_path.with_extension("json.tmp");
                if std::fs::write(&tmp, &body).is_ok() {
                    let _ = std::fs::rename(&tmp, &cache_path);
                }
            }
            Err(e) => log::warn!("rejected remote sources.json: {e}"),
        }
    });
}

fn cache_is_stale(path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return true };
    let Ok(modified) = meta.modified() else { return true };
    SystemTime::now().duration_since(modified).map_or(true, |age| age >= max_age)
}

/// Current validated snapshot of `SourcesConfig`.
pub fn config() -> SourcesConfig {
    config_lock().read().map(|g| g.clone()).unwrap_or_else(|_| SourcesConfig::embedded())
}

/// Whether a music source (`apple_music`, `spotify`, `deezer`, `soundcloud`, `zing_mp3`) is
/// both remotely enabled and currently healthy (circuit closed or ready for half-open probe).
pub fn music_enabled(key: &str) -> bool {
    let cfg = config();
    let enabled = cfg.music.get(key).map_or(true, |e| e.enabled);
    enabled && allow(key)
}

/// Ordered candidate URLs (`[primary, ...mirrors]`) for a lyrics provider key when enabled and
/// allowed by the Circuit Breaker; falls back to `default_url` if the key is omitted.
pub fn lyrics_urls(key: &str, default_url: &str) -> Vec<String> {
    if !allow(key) {
        return Vec::new();
    }
    let cfg = config();
    match cfg.lyrics.get(key) {
        Some(entry) if !entry.enabled => Vec::new(),
        Some(entry) => {
            let mut urls = Vec::with_capacity(1 + entry.mirrors.len());
            urls.push(entry.url.clone());
            urls.extend(entry.mirrors.iter().cloned());
            urls
        }
        None => vec![default_url.to_owned()],
    }
}

/// Check if the Circuit Breaker permits calling `key` right now.
pub fn allow(key: &str) -> bool {
    allow_at(key, Instant::now())
}

fn allow_at(key: &str, now: Instant) -> bool {
    let Ok(guard) = breakers_lock().lock() else { return true };
    match guard.get(key).and_then(|s| s.open_until) {
        Some(until) if now < until => false,
        _ => true,
    }
}

/// Mark `key` as healthy (resets consecutive failure counter and closes any open circuit).
pub fn record_ok(key: &str) {
    if let Ok(mut guard) = breakers_lock().lock()
        && let Some(st) = guard.get_mut(key)
    {
        st.consecutive_failures = 0;
        st.open_until = None;
    }
}

/// Record a network/timeout/5xx failure for `key`; opens the circuit after `failure_threshold`
/// consecutive failures so Muziz skips stalled providers cleanly during `cooldown_secs`.
pub fn record_fail(key: &str) {
    let cfg = config().circuit_breaker;
    record_fail_at(key, Instant::now(), cfg.failure_threshold, Duration::from_secs(cfg.cooldown_secs));
}

fn record_fail_at(key: &str, now: Instant, threshold: u32, cooldown: Duration) {
    let Ok(mut guard) = breakers_lock().lock() else { return };
    let st = guard.entry(key.to_owned()).or_default();
    st.consecutive_failures = st.consecutive_failures.saturating_add(1);
    if st.consecutive_failures >= threshold.max(1) {
        let was_open = st.open_until.is_some_and(|u| now < u);
        st.open_until = Some(now + cooldown);
        if !was_open {
            log::warn!("source circuit open: {key} (cooling down {}s after {} failures)", cooldown.as_secs(), st.consecutive_failures);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_sources_json_is_valid_and_https_only() {
        let cfg = SourcesConfig::parse_and_validate(EMBEDDED_JSON).expect("embedded config valid");
        assert_eq!(cfg.schema_version, 1);
        assert!(cfg.music.get("apple_music").is_some_and(|m| m.enabled));
        assert!(cfg.music.get("zing_mp3").is_some_and(|m| m.enabled));
        assert_eq!(cfg.lyrics.len(), 7);
        for (k, v) in &cfg.lyrics {
            assert!(v.url.starts_with("https://"), "non-https url for {k}");
        }
    }

    #[test]
    fn remote_validation_rejects_non_https_and_invalid_schema() {
        let bad_proto = EMBEDDED_JSON.replace("https://lrclib.net/api/search", "http://evil.example/search");
        assert!(SourcesConfig::parse_and_validate(&bad_proto).is_err());

        let bad_schema = EMBEDDED_JSON.replace("\"schema_version\": 1", "\"schema_version\": 99");
        assert!(SourcesConfig::parse_and_validate(&bad_schema).is_err());
    }

    #[test]
    fn circuit_breaker_opens_after_threshold_and_recovers_after_cooldown() {
        let key = "test_breaker_provider";
        let t0 = Instant::now();
        record_ok(key);
        assert!(allow_at(key, t0));
        record_fail_at(key, t0, 3, Duration::from_secs(60));
        assert!(allow_at(key, t0));
        record_fail_at(key, t0, 3, Duration::from_secs(60));
        assert!(allow_at(key, t0));
        // 3rd consecutive failure opens the circuit.
        record_fail_at(key, t0, 3, Duration::from_secs(60));
        assert!(!allow_at(key, t0 + Duration::from_secs(10)));
        assert!(!allow_at(key, t0 + Duration::from_secs(59)));
        // Half-open probe permitted once cooldown elapses.
        assert!(allow_at(key, t0 + Duration::from_secs(61)));
        record_ok(key);
        assert!(allow_at(key, t0 + Duration::from_secs(62)));
    }
}
