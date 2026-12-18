//! Spotify-inspired personalized recommendation engine (`TasteProfile`).
//!
//! Combines implicit and explicit listening signals into a persistent local taste model
//! (`<data_dir>/taste_profile.json`):
//! - **Decayed Artist & Track Affinity** (14-day exponential half-life so recent obsessions lead
//!   while long-term favorites stay anchored).
//! - **Completion vs. Early-Skip Signals** (full listens boost affinity; skipping within `<18s`
//!   and `<25%` strongly penalizes the track and gently cools the artist).
//! - **Item-to-Item Session Co-Occurrence Graph** (artists listened to back-to-back within a
//!   30-minute session build weighted edges for adjacent-artist discovery).
//! - **Time-of-Day Context** (Morning / Afternoon / Evening / Late Night taste buckets).
//! - **Diversity-Enforced Greedy Reranking** (artist spacing, recent-play cooldown, discovery
//!   bonus for unheard tracks, and periodic exploration slots).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::model::Track;

const PROFILE_FILE: &str = "taste_profile.json";
const HALF_LIFE_SECS: f64 = 14.0 * 86_400.0;
const SESSION_WINDOW_SECS: u64 = 30 * 60;
const MAX_RECENT: usize = 48;
const MAX_ARTISTS: usize = 260;
const MAX_TRACKS: usize = 600;
const MAX_COOCCUR_PER_ARTIST: usize = 16;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtistStats {
    pub display_name: String,
    pub affinity: f32,
    pub plays: u32,
    pub skips: u32,
    pub likes: u32,
    pub last_heard: u64,
    /// Time-of-day affinity buckets: `[morning, afternoon, evening, late_night]`.
    #[serde(default)]
    pub tod: [f32; 4],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrackStats {
    pub affinity: f32,
    pub plays: u32,
    pub skips: u32,
    pub liked: bool,
    pub last_heard: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TasteProfile {
    #[serde(default)]
    pub artists: HashMap<String, ArtistStats>,
    #[serde(default)]
    pub tracks: HashMap<String, TrackStats>,
    /// Weighted undirected session co-occurrence graph between normalized artist keys.
    #[serde(default)]
    pub cooccur: HashMap<String, HashMap<String, f32>>,
    /// Rolling recent track keys with unix timestamps for cooldown suppression.
    #[serde(default)]
    pub recent: Vec<(String, u64)>,
    /// Last engaged artist + timestamp for session co-occurrence edge updates.
    #[serde(default)]
    pub last_session_artist: Option<(String, u64)>,
    /// Whether initial warm-start from existing library likes has run.
    #[serde(default)]
    pub warmed: bool,
}

impl TasteProfile {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(PROFILE_FILE);
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        let path = data_dir.join(PROFILE_FILE);
        let tmp = data_dir.join("taste_profile.json.tmp");
        if let Ok(json) = serde_json::to_string(self)
            && std::fs::write(&tmp, json).is_ok()
        {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// Softly warm-start an empty profile using existing liked tracks or Quick Picks so
    /// recommendations feel personalized immediately on first launch.
    pub fn warm_from_tracks(&mut self, tracks: &[Track], liked: bool, now: u64) -> bool {
        if self.warmed || self.artists.len() >= 8 {
            return false;
        }
        let mut added = false;
        let bucket = tod_bucket(now);
        for t in tracks.iter().take(40) {
            let artists = track_artist_keys(t);
            for (key, display) in &artists {
                let entry = self.artists.entry(key.clone()).or_insert_with(|| ArtistStats {
                    display_name: display.clone(),
                    ..Default::default()
                });
                entry.affinity = (entry.affinity + if liked { 2.4 } else { 1.1 }).min(40.0);
                if liked {
                    entry.likes = entry.likes.saturating_add(1);
                }
                entry.last_heard = entry.last_heard.max(now);
                entry.tod[bucket] = (entry.tod[bucket] + 0.5).min(20.0);
                added = true;
            }
            if liked {
                let tkey = track_key(t);
                let ts = self.tracks.entry(tkey).or_default();
                ts.liked = true;
                ts.affinity = (ts.affinity + 3.0).min(40.0);
                ts.last_heard = ts.last_heard.max(now);
            }
        }
        if added {
            self.warmed = true;
            self.prune();
        }
        added
    }

    /// Record a completed or interrupted listen event.
    pub fn record_listen(&mut self, track: &Track, listened_secs: u32, duration_secs: u32, completed: bool, now: u64) {
        let dur = duration_secs.max(track.duration.unwrap_or(0));
        let ratio = if dur > 0 {
            (listened_secs as f32 / dur as f32).clamp(0.0, 1.0)
        } else if completed {
            1.0
        } else {
            0.0
        };
        let engaged = completed || listened_secs >= 30 || ratio >= 0.55;
        let early_skip = !completed && listened_secs >= 2 && listened_secs < 18 && (dur == 0 || ratio < 0.25);

        if !engaged && !early_skip {
            return;
        }

        let tkey = track_key(track);
        let bucket = tod_bucket(now);
        let artists = track_artist_keys(track);

        if engaged {
            let weight = if completed || ratio >= 0.85 { 3.6 } else { 2.4 };
            {
                let ts = self.tracks.entry(tkey.clone()).or_default();
                ts.plays = ts.plays.saturating_add(1);
                ts.affinity = (ts.affinity + weight).clamp(-20.0, 60.0);
                ts.last_heard = now;
            }
            self.push_recent(tkey, now);

            for (key, display) in &artists {
                let entry = self.artists.entry(key.clone()).or_insert_with(|| ArtistStats {
                    display_name: display.clone(),
                    ..Default::default()
                });
                if !display.is_empty() {
                    entry.display_name = display.clone();
                }
                entry.plays = entry.plays.saturating_add(1);
                entry.affinity = (entry.affinity + weight).clamp(-15.0, 80.0);
                entry.tod[bucket] = (entry.tod[bucket] + 1.4).min(30.0);
                entry.last_heard = now;
            }

            // Build session co-occurrence edges between the previous engaged artist and current artist(s).
            if let Some((prev_key, prev_at)) = self.last_session_artist.clone()
                && now.saturating_sub(prev_at) <= SESSION_WINDOW_SECS
            {
                for (key, _) in &artists {
                    if *key != prev_key {
                        self.add_cooccur(&prev_key, key, 1.5);
                        self.add_cooccur(key, &prev_key, 1.5);
                    }
                }
            }
            // Also link collaborating artists on the same track.
            if artists.len() >= 2 {
                let primary = &artists[0].0;
                for (other, _) in artists.iter().skip(1) {
                    if other != primary {
                        self.add_cooccur(primary, other, 2.0);
                        self.add_cooccur(other, primary, 2.0);
                    }
                }
            }
            if let Some((primary, _)) = artists.first() {
                self.last_session_artist = Some((primary.clone(), now));
            }
        } else if early_skip {
            {
                let ts = self.tracks.entry(tkey.clone()).or_default();
                ts.skips = ts.skips.saturating_add(1);
                ts.affinity = (ts.affinity - 3.2).clamp(-25.0, 60.0);
                ts.last_heard = now;
            }
            self.push_recent(tkey, now);
            for (key, display) in &artists {
                let entry = self.artists.entry(key.clone()).or_insert_with(|| ArtistStats {
                    display_name: display.clone(),
                    ..Default::default()
                });
                entry.skips = entry.skips.saturating_add(1);
                entry.affinity = (entry.affinity - 0.65).clamp(-10.0, 80.0);
                entry.last_heard = now;
            }
        }
        self.prune();
    }

    /// Record an explicit Like / Unlike action.
    pub fn record_like(&mut self, track: &Track, liked: bool, now: u64) {
        let tkey = track_key(track);
        let bucket = tod_bucket(now);
        {
            let ts = self.tracks.entry(tkey).or_default();
            ts.liked = liked;
            ts.affinity = (ts.affinity + if liked { 6.0 } else { -3.5 }).clamp(-20.0, 60.0);
            ts.last_heard = now;
        }
        for (key, display) in track_artist_keys(track) {
            let entry = self.artists.entry(key).or_insert_with(|| ArtistStats {
                display_name: display.clone(),
                ..Default::default()
            });
            if !display.is_empty() {
                entry.display_name = display;
            }
            if liked {
                entry.likes = entry.likes.saturating_add(1);
                entry.affinity = (entry.affinity + 5.0).clamp(-15.0, 80.0);
                entry.tod[bucket] = (entry.tod[bucket] + 1.8).min(30.0);
            } else {
                entry.likes = entry.likes.saturating_sub(1);
                entry.affinity = (entry.affinity - 2.5).clamp(-15.0, 80.0);
            }
            entry.last_heard = now;
        }
        self.prune();
    }

    /// Return up to `max_n` display names of the user's highest-affinity artists (blending
    /// overall decayed affinity + current time-of-day match + co-occurring discovery neighbor).
    pub fn top_seed_artists(&self, max_n: usize, now: u64) -> Vec<String> {
        let bucket = tod_bucket(now);
        let mut ranked: Vec<(&String, f32, &str)> = self
            .artists
            .iter()
            .filter(|(_, st)| !st.display_name.is_empty() && st.affinity > 0.5)
            .map(|(k, st)| {
                let d = recency_decay(now, st.last_heard);
                let s = st.affinity * d + st.tod[bucket] * 0.45 + (st.likes as f32) * 0.8;
                (k, s, st.display_name.as_str())
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

        let mut out: Vec<String> = Vec::with_capacity(max_n);
        let mut used_keys: HashSet<String> = HashSet::new();
        for (k, _, name) in ranked.iter().take(max_n) {
            if used_keys.insert((*k).clone()) {
                out.push((*name).to_owned());
            }
        }
        out
    }

    /// Return user's known artists matching `query` (diacritic-insensitive prefix, word, or
    /// 1-typo fuzzy match) paired with their decayed taste affinity score.
    pub fn matching_artists(&self, query: &str, max_n: usize, now: u64) -> Vec<(String, f32)> {
        let q = fold_vi_ascii(query);
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(String, f32)> = self
            .artists
            .values()
            .filter(|st| !st.display_name.is_empty() && st.affinity > 0.2)
            .filter_map(|st| {
                let cand = fold_vi_ascii(&st.display_name);
                let m = fuzzy_match_score(&q, &cand);
                if m <= 0.0 {
                    return None;
                }
                let aff = (st.affinity * recency_decay(now, st.last_heard)).clamp(0.0, 25.0);
                Some((st.display_name.clone(), m + aff * 0.45))
            })
            .collect();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1));
        hits.truncate(max_n);
        hits
    }

    /// Score a single candidate track using multi-factor Spotify-style taste modeling.
    pub fn score_candidate(&self, track: &Track, seed_artist: Option<&str>, top_keys: &[String], now: u64) -> f32 {
        let bucket = tod_bucket(now);
        let artists = track_artist_keys(track);
        let tkey = track_key(track);

        // 1. Decayed direct artist affinity + time-of-day vibe match.
        let mut artist_score = 0.0_f32;
        let mut tod_score = 0.0_f32;
        let mut cooccur_score = 0.0_f32;
        let seed_key = seed_artist.map(norm_key).filter(|s| !s.is_empty());

        for (ak, _) in &artists {
            if let Some(st) = self.artists.get(ak) {
                let d = recency_decay(now, st.last_heard);
                artist_score += (st.affinity * d).clamp(-5.0, 26.0);
                tod_score += (st.tod[bucket] * 0.55).min(8.0);
                if st.skips > st.plays.saturating_add(2) {
                    artist_score -= 2.5;
                }
            }
            // 2. Session co-occurrence graph affinity from user's top artists & active seed artist.
            if let Some(neighbors) = self.cooccur.get(ak) {
                for tk in top_keys {
                    if let Some(&w) = neighbors.get(tk) {
                        cooccur_score = cooccur_score.max(w.min(10.0) * 1.15);
                    }
                }
                if let Some(ref sk) = seed_key
                    && let Some(&w) = neighbors.get(sk)
                {
                    cooccur_score = cooccur_score.max(w.min(10.0) * 1.45);
                }
            }
            // Direct seed artist resonance (mild, so Radio doesn't loop only one artist).
            if let Some(ref sk) = seed_key
                && ak == sk
            {
                cooccur_score += 1.6;
            }
        }
        artist_score = artist_score.min(28.0);

        // 3. Track familiarity vs. discovery bonus & early-skip suppression.
        let mut track_score = 0.0_f32;
        if let Some(ts) = self.tracks.get(&tkey) {
            let d = recency_decay(now, ts.last_heard);
            if ts.skips > 0 && !ts.liked {
                track_score -= (ts.skips as f32) * 5.0;
            }
            if ts.liked {
                track_score += 2.6 * d;
            } else if ts.plays > 0 {
                track_score += (ts.affinity * 0.25 * d).clamp(-8.0, 3.0);
            }
        } else if artist_score > 1.5 || cooccur_score > 1.0 {
            // Unheard song from an artist the user enjoys or an adjacent graph neighbor:
            // Spotify-style Discover Weekly novelty boost!
            track_score += 2.8;
        } else {
            // Fresh general discovery track.
            track_score += 0.6;
        }

        // 4. Recent-play cooldown penalty so mixes stay fresh.
        let mut recent_penalty = 0.0_f32;
        if let Some((pos, &(_, heard_at))) = self.recent.iter().rev().enumerate().find(|(_, (k, _))| k == &tkey) {
            let age_hours = now.saturating_sub(heard_at) as f32 / 3600.0;
            if pos < 16 || age_hours < 2.0 {
                recent_penalty = 8.5;
            } else if pos < 36 || age_hours < 8.0 {
                recent_penalty = 4.2;
            }
        }

        artist_score + cooccur_score + tod_score + track_score - recent_penalty
    }

    /// Deduplicate, score, and greedily rerank candidates with artist spacing, source balance,
    /// and periodic discovery slots (used for Home "Đề xuất cho bạn" & Radio/Autoplay).
    pub fn rank_candidates(&self, candidates: Vec<Track>, seed_artist: Option<&str>, limit: usize, now: u64) -> Vec<Track> {
        if candidates.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut unique: Vec<Track> = Vec::with_capacity(candidates.len());
        for t in candidates {
            if !unique.iter().any(|existing| crate::sources::is_same_track(existing, &t)) {
                unique.push(t);
            }
        }
        let top_keys: Vec<String> = {
            let mut v: Vec<(&String, f32)> = self
                .artists
                .iter()
                .map(|(k, st)| (k, st.affinity * recency_decay(now, st.last_heard)))
                .collect();
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            v.into_iter().take(8).map(|(k, _)| k.clone()).collect()
        };

        struct PoolItem {
            track: Track,
            primary_artist: String,
            source: &'static str,
            base_score: f32,
            unheard: bool,
        }

        let mut pool: Vec<PoolItem> = unique
            .into_iter()
            .enumerate()
            .map(|(orig_idx, track)| {
                let primary_artist = track_artist_keys(&track).into_iter().next().map(|(k, _)| k).unwrap_or_default();
                let source = crate::sources::track_source_label(&track.id);
                let unheard = !self.tracks.contains_key(&track_key(&track));
                // Preserve gentle original chart/radio order tie-breaker so brand-new profiles still get top hits.
                let order_bias = (1.0 - (orig_idx as f32 / 120.0).min(1.0)) * 0.9;
                let base_score = self.score_candidate(&track, seed_artist, &top_keys, now) + order_bias;
                PoolItem { track, primary_artist, source, base_score, unheard }
            })
            .collect();

        let mut out: Vec<Track> = Vec::with_capacity(limit.min(pool.len()));
        let mut artist_counts: HashMap<String, usize> = HashMap::new();
        let mut recent_artists: Vec<String> = Vec::new();
        let mut recent_sources: Vec<&'static str> = Vec::new();

        while out.len() < limit && !pool.is_empty() {
            let slot = out.len();
            // Every 5th slot favors fresh discovery (unheard tracks).
            let discovery_slot = slot % 5 == 4;

            let mut best_i = 0;
            let mut best_eff = f32::NEG_INFINITY;

            for (i, item) in pool.iter().enumerate() {
                let mut eff = item.base_score;
                if !item.primary_artist.is_empty() {
                    let count = artist_counts.get(&item.primary_artist).copied().unwrap_or(0);
                    if count >= 3 {
                        eff -= 18.0;
                    } else if count > 0 {
                        eff -= (count as f32) * 3.2;
                    }
                    if recent_artists.iter().rev().take(3).any(|a| a == &item.primary_artist) {
                        eff -= 7.5;
                    }
                }
                if !recent_sources.iter().rev().take(2).any(|&s| s == item.source) {
                    eff += 0.45;
                }
                if discovery_slot && item.unheard {
                    eff += 2.6;
                }
                if eff > best_eff {
                    best_eff = eff;
                    best_i = i;
                }
            }

            let chosen = pool.swap_remove(best_i);
            if !chosen.primary_artist.is_empty() {
                *artist_counts.entry(chosen.primary_artist.clone()).or_insert(0) += 1;
                recent_artists.push(chosen.primary_artist);
            }
            recent_sources.push(chosen.source);
            out.push(chosen.track);
        }
        out
    }

    fn push_recent(&mut self, key: String, now: u64) {
        self.recent.retain(|(k, _)| k != &key);
        self.recent.push((key, now));
        if self.recent.len() > MAX_RECENT {
            let drop_n = self.recent.len() - MAX_RECENT;
            self.recent.drain(0..drop_n);
        }
    }

    fn add_cooccur(&mut self, a: &str, b: &str, delta: f32) {
        let map = self.cooccur.entry(a.to_owned()).or_default();
        let entry = map.entry(b.to_owned()).or_insert(0.0);
        *entry = (*entry + delta).min(20.0);
        if map.len() > MAX_COOCCUR_PER_ARTIST {
            let mut pairs: Vec<(String, f32)> = map.drain().collect();
            pairs.sort_by(|x, y| y.1.total_cmp(&x.1));
            for (k, v) in pairs.into_iter().take(MAX_COOCCUR_PER_ARTIST) {
                map.insert(k, v);
            }
        }
    }

    fn prune(&mut self) {
        if self.artists.len() > MAX_ARTISTS {
            let mut keys: Vec<(String, u64, f32)> = self.artists.iter().map(|(k, v)| (k.clone(), v.last_heard, v.affinity)).collect();
            keys.sort_by(|a, b| b.2.total_cmp(&a.2).then(b.1.cmp(&a.1)));
            let keep: HashSet<String> = keys.into_iter().take(MAX_ARTISTS).map(|(k, _, _)| k).collect();
            self.artists.retain(|k, _| keep.contains(k));
            self.cooccur.retain(|k, _| keep.contains(k));
        }
        if self.tracks.len() > MAX_TRACKS {
            let mut keys: Vec<(String, u64, bool)> = self.tracks.iter().map(|(k, v)| (k.clone(), v.last_heard, v.liked)).collect();
            keys.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
            let keep: HashSet<String> = keys.into_iter().take(MAX_TRACKS).map(|(k, _, _)| k).collect();
            self.tracks.retain(|k, _| keep.contains(k));
        }
    }
}

fn recency_decay(now: u64, last_heard: u64) -> f32 {
    let age = now.saturating_sub(last_heard) as f64;
    let exp = 0.5_f64.powf(age / HALF_LIFE_SECS) as f32;
    0.25 + 0.75 * exp
}

/// Approximate local time-of-day bucket from unix seconds (UTC+7 fallback if TZ unavailable).
fn tod_bucket(now: u64) -> usize {
    // Use local hour via simple offset when available; 7h offset matches VN default cleanly.
    let hour = ((now / 3600 + 7) % 24) as u32;
    match hour {
        5..=10 => 0,
        11..=16 => 1,
        17..=21 => 2,
        _ => 3,
    }
}

fn norm_key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Fold Vietnamese / Latin diacritics (`đ/Đ -> d`, strip NFD combining marks), lowercase,
/// and collapse whitespace for fast accent-insensitive prefix and fuzzy matching.
pub fn fold_vi_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.nfd() {
        if unicode_normalization::char::is_combining_mark(ch) {
            continue;
        }
        let mapped = match ch {
            'đ' | 'Đ' => 'd',
            c => c,
        };
        for lc in mapped.to_lowercase() {
            if lc.is_alphanumeric() {
                out.push(lc);
                prev_space = false;
            } else if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Score how well `candidate_folded` matches `query_folded` (both already passed through
/// [`fold_vi_ascii`]): exact prefix > word-boundary prefix > substring > 1-edit typo match.
pub fn fuzzy_match_score(query_folded: &str, candidate_folded: &str) -> f32 {
    if query_folded.is_empty() || candidate_folded.is_empty() {
        return 0.0;
    }
    if candidate_folded == query_folded {
        return 18.0;
    }
    if candidate_folded.starts_with(query_folded) {
        return 15.0;
    }
    // Check word-boundary prefix on any word (e.g. "siro" matching "mr siro").
    if candidate_folded.split(' ').any(|w| w.starts_with(query_folded)) {
        return 11.5;
    }
    if candidate_folded.contains(query_folded) {
        return 7.5;
    }
    // Multi-word token match: every query word matches a word prefix in candidate.
    let q_words: Vec<&str> = query_folded.split(' ').filter(|w| !w.is_empty()).collect();
    let c_words: Vec<&str> = candidate_folded.split(' ').filter(|w| !w.is_empty()).collect();
    if q_words.len() >= 2 && q_words.iter().all(|qw| c_words.iter().any(|cw| cw.starts_with(qw))) {
        return 9.5;
    }
    // 1-typo tolerance for queries >= 4 chars (handles e.g. "mr srio", "son tugn").
    if query_folded.len() >= 4 {
        let q_len = query_folded.chars().count();
        let prefix: String = candidate_folded.chars().take(q_len + 1).collect();
        if edit_distance_le_1(query_folded, &prefix)
            || c_words.iter().any(|cw| cw.len() >= 4 && edit_distance_le_1(query_folded, cw))
        {
            return 4.5;
        }
    }
    0.0
}

fn edit_distance_le_1(a: &str, b: &str) -> bool {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let (la, lb) = (av.len(), bv.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < la && j < lb {
        if av[i] == bv[j] {
            i += 1;
            j += 1;
        } else {
            // Allow adjacent transposition (e.g. "srio" -> "siro") as 1 edit.
            if i + 1 < la && j + 1 < lb && av[i] == bv[j + 1] && av[i + 1] == bv[j] {
                edits += 1;
                i += 2;
                j += 2;
            } else {
                edits += 1;
                if la > lb {
                    i += 1;
                } else if lb > la {
                    j += 1;
                } else {
                    i += 1;
                    j += 1;
                }
            }
            if edits > 1 {
                return false;
            }
        }
    }
    if i < la || j < lb {
        edits += 1;
    }
    edits <= 1
}

fn track_artist_keys(track: &Track) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for a in &track.artists {
        for part in a.name.split(&[',', '&', '×'][..]) {
            let trimmed = part.trim();
            let k = norm_key(trimmed);
            if !k.is_empty() && !out.iter().any(|(ek, _)| ek == &k) {
                out.push((k, trimmed.to_owned()));
            }
        }
    }
    out
}

fn track_key(track: &Track) -> String {
    let primary = track.artists.first().map(|a| norm_key(&a.name)).unwrap_or_default();
    format!("{}|{}", norm_key(&track.title), primary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Link;

    fn trk(id: &str, title: &str, artist: &str) -> Track {
        Track {
            id: id.to_owned(),
            title: title.to_owned(),
            artists: vec![Link { name: artist.to_owned(), id: None }],
            album: None,
            duration: Some(210),
            thumbs: Vec::new(),
            track_nr: None,
            plays: None,
            music_video: false,
            video: false,
            explicit: false,
            stands_for: None,
        }
    }

    #[test]
    fn spotify_taste_profile_ranks_liked_and_cooccurring_above_skipped_and_enforces_diversity() {
        let mut p = TasteProfile::default();
        let now = 1_760_000_000_u64;

        let favorite = trk("am:1", "Hôm Nay Tôi Buồn", "Phùng Khánh Linh");
        let neighbor = trk("sp:1", "Lạ Lùng", "Vũ.");
        let skipped = trk("dz:1", "Skip Track", "Boring Artist");

        p.record_like(&favorite, true, now - 600);
        p.record_listen(&favorite, 200, 210, true, now - 500);
        // Listen to Vũ. right after Phùng Khánh Linh -> builds session co-occurrence edge!
        p.record_listen(&neighbor, 195, 210, true, now - 250);
        // Early skip after 6 seconds -> strong negative signal.
        p.record_listen(&skipped, 6, 210, false, now - 100);

        let seeds = p.top_seed_artists(3, now);
        assert_eq!(seeds.first().map(String::as_str), Some("Phùng Khánh Linh"));

        let cands = vec![
            skipped.clone(),
            trk("am:2", "Giữa Một Vạn Người", "Phùng Khánh Linh"), // unheard by favorite artist
            trk("am:3", "Em Đau", "Phùng Khánh Linh"),
            trk("sp:2", "Bước Qua Nhau", "Vũ."),                    // unheard by co-occurring artist
            trk("zg:1:", "Random Hit", "Other Artist"),
        ];
        let ranked = p.rank_candidates(cands, Some("Phùng Khánh Linh"), 5, now);
        let ids: Vec<&str> = ranked.iter().map(|t| t.id.as_str()).collect();
        // Unheard favorite-artist track leads; co-occurring artist follows before repeating the same artist; skipped track sinks last.
        assert_eq!(ids[0], "am:2");
        assert_eq!(ids[1], "sp:2");
        assert_eq!(*ids.last().unwrap(), "dz:1");
    }

    #[test]
    fn vietnamese_fuzzy_prediction_matches_diacritics_and_typos() {
        assert_eq!(fold_vi_ascii("Sơn Tùng M-TP"), "son tung m tp");
        assert_eq!(fold_vi_ascii("Một Bước Yêu Vạn Dặm Đau"), "mot buoc yeu van dam dau");
        assert!(fuzzy_match_score(&fold_vi_ascii("son tung"), &fold_vi_ascii("Sơn Tùng M-TP")) >= 15.0);
        assert!(fuzzy_match_score(&fold_vi_ascii("mr srio"), &fold_vi_ascii("Mr. Siro")) >= 4.0);
        assert!(fuzzy_match_score(&fold_vi_ascii("mot buoc"), &fold_vi_ascii("Một Bước Yêu")) >= 15.0);
        assert_eq!(fuzzy_match_score(&fold_vi_ascii("xyz"), &fold_vi_ascii("Mr. Siro")), 0.0);
    }
}
