//! YouTube Music InnerTube API client for Muziz Android TV.
//! Supports Home, Explore, Charts (with 69+ country regions & Top Artists), Smart Search
//! (including lyrics-snippet & Vietnamese mood context), Artist/Album/Playlist, Radio queue,
//! and signed-in Liked Songs 2-way sync via SAPISIDHASH.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::lyrics;
use crate::model::*;

const ORIGIN: &str = "https://music.youtube.com";
const WEB_REMIX_VER: &str = "1.20260401.01.00";
const YT_WEB_VER: &str = "2.20250401.01.00";
const YT_MUSIC_CHANNEL: &str = "UC-9-kyTW8ZkZNDHQJ6FgpwQ";
const WEB_UA: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Replace upstream "YouTube Music" display labels with "Muziz" while keeping plain "YouTube" intact.
pub fn rebrand_text(s: &str) -> String {
    if !(s.contains("YouTube Music")
        || s.contains("Youtube Music")
        || s.contains("YOUTUBE MUSIC")
        || s.contains("youtube music"))
    {
        return s.to_owned();
    }
    s.replace("YouTube Music", "Muziz")
        .replace("Youtube Music", "Muziz")
        .replace("YOUTUBE MUSIC", "MUZIZ")
        .replace("youtube music", "Muziz")
}

pub struct YtmClient {
    pub http: reqwest::Client,
    cookie: RwLock<Option<String>>,
    visitor_data: RwLock<String>,
    hl: RwLock<String>,
    gl: RwLock<String>,
}

impl YtmClient {
    pub fn new(hl: &str, gl: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .gzip(true)
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self {
            http,
            cookie: RwLock::new(None),
            visitor_data: RwLock::new(String::new()),
            hl: RwLock::new(hl.to_owned()),
            gl: RwLock::new(gl.to_owned()),
        })
    }

    pub fn set_cookie(&self, cookie: Option<String>) {
        let cleaned = cookie
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
        if let Ok(mut guard) = self.cookie.write() {
            *guard = cleaned;
        }
    }

    pub fn set_locale(&self, hl: &str, gl: &str) {
        if let Ok(mut h) = self.hl.write() {
            *h = hl.to_owned();
        }
        if let Ok(mut g) = self.gl.write() {
            *g = gl.to_owned();
        }
    }

    pub fn is_logged_in(&self) -> bool {
        self.cookie
            .read()
            .ok()
            .and_then(|c| c.as_ref().and_then(|s| extract_sapisid(s)))
            .is_some()
    }

    pub fn visitor_data(&self) -> String {
        self.visitor_data
            .read()
            .map(|v| v.clone())
            .unwrap_or_default()
    }

    pub fn gl(&self) -> String {
        self.gl.read().map(|g| g.clone()).unwrap_or_else(|_| "VN".into())
    }

    async fn call(&self, endpoint: &str, mut body: Value, use_auth: bool) -> Result<Value> {
        let hl = self.hl.read().map(|h| h.clone()).unwrap_or_else(|_| "vi".into());
        let gl = self.gl.read().map(|g| g.clone()).unwrap_or_else(|_| "VN".into());
        let vd = self.visitor_data();

        let mut client_obj = json!({
            "clientName": "WEB_REMIX",
            "clientVersion": WEB_REMIX_VER,
            "hl": hl,
            "gl": gl,
        });
        if !vd.is_empty() {
            client_obj["visitorData"] = Value::String(vd.clone());
        }
        if let Some(map) = body.as_object_mut() {
            map.insert("context".into(), json!({ "client": client_obj }));
        }

        let url = format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false");
        let mut req = self
            .http
            .post(&url)
            .header("User-Agent", WEB_UA)
            .header("Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", WEB_REMIX_VER)
            .json(&body);

        if !vd.is_empty() {
            req = req.header("X-Goog-Visitor-Id", vd);
        }

        if use_auth {
            let cookie_opt = self.cookie.read().ok().and_then(|c| c.clone());
            if let Some(cookie) = cookie_opt {
                if let Some(sapisid) = extract_sapisid(&cookie) {
                    let auth = sapisid_hash(&sapisid, ORIGIN);
                    req = req
                        .header("Cookie", cookie)
                        .header("Authorization", auth)
                        .header("X-Origin", ORIGIN);
                }
            }
        }

        let v: Value = req.send().await?.error_for_status()?.json().await?;
        if let Some(new_vd) = v["responseContext"]["visitorData"].as_str() {
            if !new_vd.is_empty() {
                if let Ok(mut guard) = self.visitor_data.write() {
                    *guard = new_vd.to_owned();
                }
            }
        }
        Ok(v)
    }

    pub async fn account_status(&self) -> AccountStatus {
        if !self.is_logged_in() {
            return AccountStatus::default();
        }
        let Ok(v) = self.call("account/account_menu", json!({}), true).await else {
            return AccountStatus { logged_in: true, name: None, avatar: None };
        };
        let hdr = &v["actions"][0]["openPopupAction"]["popup"]["multiPageMenuRenderer"]["header"]
            ["activeAccountHeaderRenderer"];
        let name = text(&hdr["accountName"]);
        let avatar = best_thumb(&hdr["accountPhoto"]);
        AccountStatus {
            logged_in: name.is_some() || self.is_logged_in(),
            name,
            avatar,
        }
    }

    pub async fn home(&self, mood_params: Option<&str>, chart_country: Option<&str>) -> Result<HomePage> {
        let mut body = json!({ "browseId": "FEmusic_home" });
        if let Some(p) = mood_params.filter(|s| !s.is_empty()) {
            body["params"] = Value::String(p.to_owned());
        }
        let auth = self.is_logged_in();
        let (home_res, charts_res, featured_shelves) = tokio::join!(
            self.call("browse", body, auth),
            async {
                if mood_params.is_some() {
                    None
                } else {
                    self.charts(chart_country).await.ok()
                }
            },
            async {
                if mood_params.is_some() {
                    Vec::new()
                } else {
                    self.fetch_youtube_featured_shelves().await
                }
            }
        );
        let v = home_res?;
        let mut page = parse_home(&v);
        if !featured_shelves.is_empty() {
            // Replace any generic "Video âm nhạc" shelf or insert featured hits/trending cleanly near top.
            page.shelves.retain(|s| {
                let low = s.title.to_lowercase();
                !(low.contains("video âm nhạc") || low == "music videos")
            });
            let insert_at = page.shelves.len().min(2);
            for (i, shelf) in featured_shelves.into_iter().enumerate() {
                page.shelves.insert(insert_at + i, shelf);
            }
        }
        if let Some(c) = charts_res {
            page.top_artists = c.top_artists;
        }
        Ok(page)
    }

    async fn fetch_youtube_featured_shelves(&self) -> Vec<Shelf> {
        let hl = self.hl.read().map(|h| h.clone()).unwrap_or_else(|_| "vi".into());
        let gl = self.gl();
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": YT_WEB_VER,
                    "hl": hl,
                    "gl": gl,
                }
            },
            "browseId": YT_MUSIC_CHANNEL,
        });
        let Ok(resp) = self
            .http
            .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
            .header("User-Agent", WEB_UA)
            .header("Cookie", "SOCS=CAISAiAD")
            .timeout(Duration::from_secs(6))
            .json(&body)
            .send()
            .await
        else {
            return Vec::new();
        };
        let Ok(v) = resp.json::<Value>().await else {
            return Vec::new();
        };
        parse_youtube_featured_shelves(&v)
    }

    pub async fn charts(&self, country: Option<&str>) -> Result<ChartsPage> {
        let code = country
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.gl());
        let body = json!({
            "browseId": "FEmusic_charts",
            "params": "sgYPRkVtdXNpY19leHBsb3Jl",
            "formData": { "selectedValues": [code] },
        });
        let v = self.call("browse", body, false).await?;
        Ok(parse_charts(&v, &code))
    }

    pub async fn explore(&self, country: Option<&str>) -> Result<ExplorePage> {
        let auth = self.is_logged_in();
        let (charts_res, new_res, new_vid_res, moods_res) = tokio::join!(
            self.charts(country),
            self.call("browse", json!({ "browseId": "FEmusic_new_releases_albums" }), auth),
            self.call("browse", json!({ "browseId": "FEmusic_new_releases_videos" }), auth),
            self.call("browse", json!({ "browseId": "FEmusic_moods_and_genres" }), auth),
        );
        let charts = charts_res?;
        let new_albums = new_res
            .ok()
            .map(|v| parse_grid_cards(&v))
            .unwrap_or_default();
        let new_videos = new_vid_res
            .ok()
            .map(|v| {
                let mut cards = parse_grid_cards(&v);
                if cards.is_empty() {
                    for sh in parse_shelves(&v) {
                        if let ShelfKind::Cards { cards: c } = sh.kind {
                            cards.extend(c);
                        }
                    }
                }
                for c in &mut cards {
                    c.wide = true;
                }
                cards
            })
            .unwrap_or_default();
        let mood_groups = moods_res
            .ok()
            .map(|v| parse_mood_groups(&v))
            .unwrap_or_default();
        Ok(ExplorePage {
            new_albums,
            new_videos,
            charts,
            mood_groups,
        })
    }

    pub async fn mood(&self, params: &str) -> Result<Vec<Shelf>> {
        let v = self
            .call(
                "browse",
                json!({ "browseId": "FEmusic_moods_and_genres_category", "params": params }),
                self.is_logged_in(),
            )
            .await?;
        Ok(parse_shelves(&v))
    }

    pub async fn search(&self, query: &str) -> Result<SearchPage> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(SearchPage::default());
        }
        let mood_ctx = detect_mood_context(trimmed);
        let effective_query = mood_ctx
            .as_ref()
            .map(|(_, expanded)| expanded.as_str())
            .unwrap_or(trimmed);
        let auth = self.is_logged_in();
        let hl = self.hl.read().map(|h| h.clone()).unwrap_or_else(|_| "vi".into());
        let gl = self.gl();

        let (general_res, songs_res, yt_videos, lyric_hits) = tokio::join!(
            self.call("search", json!({ "query": effective_query }), auth),
            self.call(
                "search",
                json!({ "query": effective_query, "params": "EgWKAQIIAWoMEAMQBBAJEAoQBRAV" }),
                auth,
            ),
            fetch_youtube_web_videos(&self.http, trimmed, &hl, &gl),
            async {
                if mood_ctx.is_some() {
                    Vec::new()
                } else {
                    lyrics::search_lyrics_snippets(&self.http, trimmed).await
                }
            }
        );

        let mut page = SearchPage {
            query: trimmed.to_owned(),
            mood_badge: mood_ctx.map(|(badge, _)| badge),
            ..Default::default()
        };

        if let Ok(v) = general_res {
            parse_search_results(&v, &mut page);
        }
        if let Ok(v) = songs_res {
            let mut seen: HashSet<String> = page.songs.iter().map(|t| t.id.clone()).collect();
            for t in parse_search_tracks(&v) {
                if seen.insert(t.id.clone()) {
                    page.songs.push(t);
                }
            }
        }
        if !yt_videos.is_empty() {
            let mut seen_v: HashSet<String> = page.videos.iter().map(|t| t.id.clone()).collect();
            for v in yt_videos {
                if seen_v.insert(v.id.clone()) {
                    page.videos.push(v);
                }
            }
        }

        // Resolve lyric snippet matches to playable YouTube Music tracks concurrently.
        if !lyric_hits.is_empty() {
            let mut set = tokio::task::JoinSet::new();
            for (idx, hit) in lyric_hits.into_iter().enumerate() {
                let q_str = format!("{} {}", hit.title, hit.artist);
                let http = self.http.clone();
                let hl = self.hl.read().map(|h| h.clone()).unwrap_or_else(|_| "vi".into());
                let gl = self.gl();
                set.spawn(async move {
                    let body = json!({
                        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VER, "hl": hl, "gl": gl } },
                        "query": q_str,
                        "params": "EgWKAQIIAWoMEAMQBBAJEAoQBRAV"
                    });
                    let resp = http
                        .post(format!("{ORIGIN}/youtubei/v1/search?prettyPrint=false"))
                        .header("User-Agent", WEB_UA)
                        .header("Origin", ORIGIN)
                        .timeout(Duration::from_millis(2400))
                        .json(&body)
                        .send()
                        .await
                        .ok()?
                        .json::<Value>()
                        .await
                        .ok()?;
                    let track = parse_search_tracks(&resp).into_iter().next()?;
                    Some((idx, LyricMatch { track, snippet: hit.snippet }))
                });
            }
            let mut resolved = Vec::new();
            while let Some(res) = set.join_next().await {
                if let Ok(Some(item)) = res {
                    resolved.push(item);
                }
            }
            resolved.sort_by_key(|(idx, _)| *idx);
            let mut seen = HashSet::new();
            for (_, m) in resolved {
                if seen.insert(m.track.id.clone()) {
                    page.lyric_matches.push(m);
                }
            }
        }

        Ok(page)
    }

    pub async fn collection(&self, id: &str, is_album: bool) -> Result<CollectionPage> {
        let browse_id = if is_album || id.starts_with("VL") || id.starts_with("MPRE") || id.starts_with("FEmusic") {
            id.to_owned()
        } else {
            format!("VL{id}")
        };
        let v = self
            .call("browse", json!({ "browseId": browse_id }), self.is_logged_in())
            .await?;
        Ok(parse_collection(&v, id, is_album))
    }

    pub async fn liked_songs(&self) -> Result<CollectionPage> {
        if !self.is_logged_in() {
            return Ok(CollectionPage {
                id: "LM".into(),
                title: "Bài hát đã thích".into(),
                ..Default::default()
            });
        }
        self.collection("LM", false).await
    }

    pub async fn library_playlists(&self) -> Result<Vec<Card>> {
        if !self.is_logged_in() {
            return Ok(Vec::new());
        }
        let v = self
            .call("browse", json!({ "browseId": "FEmusic_liked_playlists" }), true)
            .await?;
        Ok(parse_grid_cards(&v))
    }

    pub async fn set_like(&self, video_id: &str, liked: bool) -> Result<()> {
        if !self.is_logged_in() {
            return Err(anyhow!("Chưa đăng nhập Muziz"));
        }
        let ep = if liked { "like/like" } else { "like/removelike" };
        self.call(ep, json!({ "target": { "videoId": video_id } }), true)
            .await?;
        Ok(())
    }

    pub async fn artist(&self, channel_id: &str) -> Result<ArtistDetailPage> {
        let v = self
            .call("browse", json!({ "browseId": channel_id }), self.is_logged_in())
            .await?;
        Ok(parse_artist(&v, channel_id))
    }

    pub async fn radio(&self, video_id: &str) -> Result<Vec<Track>> {
        let body = json!({
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true,
        });
        let v = self.call("next", body, self.is_logged_in()).await?;
        Ok(parse_radio(&v))
    }

    pub async fn resolve_stream(&self, video_id: &str) -> Result<ResolvedStream> {
        crate::stream::resolve_stream(&self.http, video_id, &self.visitor_data()).await
    }

    pub async fn lyrics(&self, title: &str, artist: &str, duration_secs: Option<u32>) -> Option<LyricsResult> {
        lyrics::fetch_lyrics(&self.http, title, artist, duration_secs).await
    }
}

// ------------------------------------------------------------------ auth helpers

fn extract_sapisid(cookie: &str) -> Option<String> {
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            if k == "__Secure-3PAPISID" || k == "SAPISID" {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_owned());
                }
            }
        }
    }
    None
}

fn sapisid_hash(sapisid: &str, origin: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hasher = Sha1::new();
    hasher.update(format!("{ts} {sapisid} {origin}").as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("SAPISIDHASH {ts}_{hex}")
}

// ------------------------------------------------------------------ mood detection

fn detect_mood_context(query: &str) -> Option<(String, String)> {
    let q = query.to_lowercase();
    let rules: &[(&[&str], &str, &str)] = &[
        (&["trời mưa", "buồn", "thất tình", "sad rain"], "Tâm trạng: Buồn & Trời mưa", "nhạc buồn chill trời mưa acoustic"),
        (&["tập trung", "học bài", "làm việc", "focus", "study"], "Tâm trạng: Tập trung & Học tập", "lofi chill instrumental study focus"),
        (&["ngủ", "đêm khuya", "chill night", "sleep"], "Tâm trạng: Chill Đêm Khuya", "nhạc chill đêm khuya thư giãn piano"),
        (&["tập gym", "workout", "chạy bộ", "sôi động"], "Tâm trạng: Năng lượng & Workout", "nhạc remix edm sôi động tập gym"),
        (&["không lời", "piano", "acoustic", "cafe"], "Tâm trạng: Không lời & Acoustic", "nhạc không lời piano acoustic thư giãn"),
    ];
    for (keywords, badge, expanded) in rules {
        if keywords.iter().any(|kw| q.contains(kw)) {
            return Some(((*badge).to_owned(), (*expanded).to_owned()));
        }
    }
    None
}

// ------------------------------------------------------------------ JSON parsing helpers

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn runs(v: &Value) -> impl Iterator<Item = &Value> {
    arr(&v["runs"]).iter()
}

fn text(v: &Value) -> Option<String> {
    let s: String = runs(v).filter_map(|r| r["text"].as_str()).collect();
    if s.trim().is_empty() {
        v["simpleText"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    } else {
        Some(s)
    }
}

fn best_thumb(v: &Value) -> Option<String> {
    let list = arr(&v["thumbnails"]);
    let best = list
        .iter()
        .max_by_key(|t| t["width"].as_u64().unwrap_or(0))
        .and_then(|t| t["url"].as_str())?;
    // Upgrade Google usercontent thumbnails to crisp 544px for 4K TVs.
    if best.contains("lh3.googleusercontent.com") && best.contains("=w") {
        if let Some(i) = best.rfind("=w") {
            return Some(format!("{}=w544-h544-l90-rj", &best[..i]));
        }
    }
    Some(best.to_owned())
}

fn thumb_of(r: &Value) -> String {
    best_thumb(&r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"])
        .or_else(|| best_thumb(&r["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]))
        .or_else(|| best_thumb(&r["thumbnail"]))
        .unwrap_or_default()
}

fn parse_duration_secs(s: &str) -> Option<u32> {
    let parts: Vec<u32> = s
        .trim()
        .split(':')
        .map(|p| p.parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

fn page_type(nav: &Value) -> Option<&str> {
    nav["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
}

fn browse_id(nav: &Value) -> Option<String> {
    nav["browseEndpoint"]["browseId"].as_str().map(str::to_owned)
}

fn parse_list_track(r: &Value) -> Option<Track> {
    let id = r["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .or_else(|| {
            runs(&r["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"])
                .find_map(|run| run["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        })?
        .to_owned();

    let title = text(&r["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"])?;
    let mut artists = Vec::new();
    let mut album_name = None;
    let mut album_id = None;
    let mut duration_secs = None;
    let mut duration_text = String::new();
    let mut plays_text = None;

    for col in arr(&r["flexColumns"]).iter().skip(1) {
        let t = &col["musicResponsiveListItemFlexColumnRenderer"]["text"];
        for run in runs(t) {
            let txt = run["text"].as_str().unwrap_or("").trim();
            if txt.is_empty() || txt == "•" || txt == "," || txt == "&" {
                continue;
            }
            let nav = &run["navigationEndpoint"];
            match page_type(nav) {
                Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL") => {
                    artists.push(ArtistRef {
                        name: txt.to_owned(),
                        id: browse_id(nav),
                    });
                }
                Some("MUSIC_PAGE_TYPE_ALBUM") => {
                    album_name = Some(txt.to_owned());
                    album_id = browse_id(nav);
                }
                _ => {
                    if let Some(d) = parse_duration_secs(txt) {
                        duration_secs = Some(d);
                        duration_text = txt.to_owned();
                    } else if txt.contains("lượt") || txt.contains("plays") || txt.contains("views") {
                        plays_text = Some(txt.to_owned());
                    } else if artists.is_empty()
                        && !matches!(txt, "Bài hát" | "Song" | "Video" | "MV")
                    {
                        artists.push(ArtistRef { name: txt.to_owned(), id: None });
                    }
                }
            }
        }
    }

    for col in arr(&r["fixedColumns"]) {
        if let Some(txt) = text(&col["musicResponsiveListItemFixedColumnRenderer"]["text"]) {
            if let Some(d) = parse_duration_secs(&txt) {
                duration_secs = Some(d);
                duration_text = txt;
            }
        }
    }

    let artist_text = artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    let explicit = arr(&r["badges"]).iter().any(|b| {
        b["musicInlineBadgeRenderer"]["icon"]["iconType"].as_str() == Some("MUSIC_EXPLICIT_BADGE")
    });

    let video_type = r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]
        ["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]
        ["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"]
        .as_str()
        .unwrap_or("");
    let is_video = matches!(video_type, "MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_UGC");

    Some(Track {
        id,
        title,
        artists,
        artist_text,
        album_name,
        album_id,
        duration_secs,
        duration_text,
        thumb: thumb_of(r),
        is_video,
        plays_text,
        explicit,
    })
}

fn parse_two_row_card(r: &Value) -> Option<Card> {
    let title = rebrand_text(&text(&r["title"])?);
    let subtitle = rebrand_text(&text(&r["subtitle"]).unwrap_or_default());
    let thumb = thumb_of(r);
    let nav = &r["navigationEndpoint"];

    if let Some(vid) = nav["watchEndpoint"]["videoId"].as_str() {
        let track = Track {
            id: vid.to_owned(),
            title: title.clone(),
            artist_text: subtitle.clone(),
            thumb: thumb.clone(),
            is_video: r["aspectRatio"].as_str() == Some("MUSIC_TWO_ROW_ITEM_THUMBNAIL_ASPECT_RATIO_RECTANGLE_16_9"),
            ..Default::default()
        };
        return Some(Card {
            id: vid.to_owned(),
            kind: CardKind::Song,
            title,
            subtitle,
            thumb,
            round: false,
            wide: track.is_video,
            track: Some(track),
        });
    }

    let bid = browse_id(nav)?;
    let (kind, id, round) = match page_type(nav)? {
        "MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK" => (CardKind::Album, bid, false),
        "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL" => (CardKind::Artist, bid, true),
        "MUSIC_PAGE_TYPE_PLAYLIST" => (
            CardKind::Playlist,
            bid.strip_prefix("VL").unwrap_or(&bid).to_owned(),
            false,
        ),
        _ => return None,
    };

    Some(Card {
        id,
        kind,
        title,
        subtitle,
        thumb,
        round,
        wide: false,
        track: None,
    })
}

fn parse_list_card(r: &Value) -> Option<Card> {
    let nav = &r["navigationEndpoint"];
    let bid = browse_id(nav)?;
    let title = rebrand_text(&text(&r["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"])?);
    let subtitle = rebrand_text(
        &text(&r["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"])
            .unwrap_or_default(),
    );
    let (kind, id, round) = match page_type(nav)? {
        "MUSIC_PAGE_TYPE_ALBUM" => (CardKind::Album, bid, false),
        "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL" => (CardKind::Artist, bid, true),
        "MUSIC_PAGE_TYPE_PLAYLIST" => (
            CardKind::Playlist,
            bid.strip_prefix("VL").unwrap_or(&bid).to_owned(),
            false,
        ),
        _ => return None,
    };
    Some(Card {
        id,
        kind,
        title,
        subtitle,
        thumb: thumb_of(r),
        round,
        wide: false,
        track: None,
    })
}

fn parse_home(v: &Value) -> HomePage {
    let tab = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"];
    let chips: Vec<Chip> = arr(&tab["header"]["chipCloudRenderer"]["chips"])
        .iter()
        .filter_map(|c| {
            let r = &c["chipCloudChipRenderer"];
            let title = text(&r["text"])?;
            let params = r["navigationEndpoint"]["browseEndpoint"]["params"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let selected = r["isSelected"].as_bool().unwrap_or(false);
            Some(Chip { title, params, selected })
        })
        .collect();
    let shelves = parse_shelves(v);
    HomePage {
        chips,
        shelves,
        top_artists: Vec::new(),
    }
}

fn parse_shelves(v: &Value) -> Vec<Shelf> {
    let sections = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    let mut shelves = Vec::new();
    for s in arr(sections) {
        let sh = &s["musicCarouselShelfRenderer"];
        if sh.is_null() {
            continue;
        }
        let hdr = &sh["header"]["musicCarouselShelfBasicHeaderRenderer"];
        let title = rebrand_text(&text(&hdr["title"]).unwrap_or_default());
        if title.is_empty() {
            continue;
        }
        let strapline = text(&hdr["strapline"]).map(|s| rebrand_text(&s));
        let mut tracks = Vec::new();
        let mut cards = Vec::new();
        for item in arr(&sh["contents"]) {
            if let Some(c) = parse_two_row_card(&item["musicTwoRowItemRenderer"]) {
                cards.push(c);
            } else if let Some(t) = parse_list_track(&item["musicResponsiveListItemRenderer"]) {
                tracks.push(t);
            }
        }
        if !tracks.is_empty() {
            shelves.push(Shelf {
                title,
                strapline,
                kind: ShelfKind::Songs { tracks },
            });
        } else if !cards.is_empty() {
            shelves.push(Shelf {
                title,
                strapline,
                kind: ShelfKind::Cards { cards },
            });
        }
    }
    shelves
}

pub fn parse_charts(v: &Value, requested_country: &str) -> ChartsPage {
    let mut page = ChartsPage::default();
    let mut choice_by_key: HashMap<&str, (&str, bool)> = HashMap::new();
    for m in arr(&v["frameworkUpdates"]["entityBatchUpdate"]["mutations"]) {
        let ch = &m["payload"]["musicFormBooleanChoice"];
        if let (Some(id), Some(tok)) = (ch["id"].as_str(), ch["opaqueToken"].as_str()) {
            choice_by_key.insert(id, (tok, ch["selected"].as_bool().unwrap_or(false)));
        }
    }

    let sections = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    let mut seen_countries = HashSet::new();
    let mut seen_artists = HashSet::new();

    for s in arr(sections) {
        // Country selector dropdown
        for sub in arr(&s["musicShelfRenderer"]["subheaders"]) {
            for start in arr(&sub["musicSideAlignedItemRenderer"]["startItems"]) {
                let btn = &start["musicSortFilterButtonRenderer"];
                for opt in arr(&btn["menu"]["musicMultiSelectMenuRenderer"]["options"]) {
                    let item = &opt["musicMultiSelectMenuItemRenderer"];
                    let Some(name) = text(&item["title"]) else { continue };
                    let Some(key) = item["formItemEntityKey"].as_str() else { continue };
                    let Some(&(code, selected)) = choice_by_key.get(key) else { continue };
                    if selected && page.selected_country.is_empty() {
                        page.selected_country = code.to_owned();
                    }
                    if seen_countries.insert(code.to_owned()) {
                        page.countries.push(ChartCountry { code: code.to_owned(), name });
                    }
                }
            }
        }

        for item in arr(&s["musicCarouselShelfRenderer"]["contents"]) {
            if let Some(card) = parse_two_row_card(&item["musicTwoRowItemRenderer"]) {
                if card.kind == CardKind::Playlist {
                    page.chart_playlists.push(card);
                }
                continue;
            }
            let r = &item["musicResponsiveListItemRenderer"];
            if let Some(card) = parse_list_card(r) {
                if card.kind == CardKind::Artist && seen_artists.insert(card.id.clone()) {
                    let idx = &r["customIndexColumn"]["musicCustomIndexColumnRenderer"];
                    let rank = text(&idx["text"])
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(page.top_artists.len() as u32 + 1);
                    let trend = match idx["icon"]["iconType"].as_str() {
                        Some("ARROW_DROP_UP") => RankTrend::Up,
                        Some("ARROW_DROP_DOWN") => RankTrend::Down,
                        _ => RankTrend::Neutral,
                    };
                    page.top_artists.push(ChartArtist {
                        id: card.id,
                        name: card.title,
                        subtitle: card.subtitle,
                        thumb: card.thumb,
                        rank,
                        trend,
                    });
                    continue;
                }
            }
            if page.top_songs.len() < 40 {
                if let Some(t) = parse_list_track(r) {
                    page.top_songs.push(t);
                }
            }
        }
    }

    if page.selected_country.is_empty() {
        page.selected_country = requested_country.to_owned();
    }
    page
}

fn parse_grid_cards(v: &Value) -> Vec<Card> {
    let sections = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    arr(sections)
        .iter()
        .flat_map(|s| arr(&s["gridRenderer"]["items"]))
        .filter_map(|i| parse_two_row_card(&i["musicTwoRowItemRenderer"]))
        .collect()
}

fn parse_mood_groups(v: &Value) -> Vec<MoodGroup> {
    let sections = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    let mut out = Vec::new();
    for s in arr(sections) {
        let grid = &s["gridRenderer"];
        if grid.is_null() {
            continue;
        }
        let title = text(&grid["header"]["gridHeaderRenderer"]["title"]).unwrap_or_default();
        let items: Vec<MoodItem> = arr(&grid["items"])
            .iter()
            .filter_map(|i| {
                let b = &i["musicNavigationButtonRenderer"];
                let label = text(&b["buttonText"])?;
                let params = b["clickCommand"]["browseEndpoint"]["params"]
                    .as_str()?
                    .to_owned();
                let color = b["solid"]["leftStripeColor"].as_u64().unwrap_or(0xFF7C3AED) as u32;
                Some(MoodItem { title: label, params, color })
            })
            .collect();
        if !items.is_empty() {
            out.push(MoodGroup { title, items });
        }
    }
    out
}

fn parse_search_results(v: &Value, page: &mut SearchPage) {
    let sections = &v["contents"]["tabbedSearchResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    for s in arr(sections) {
        let shelf = &s["musicShelfRenderer"];
        if shelf.is_null() {
            continue;
        }
        let heading = text(&shelf["title"]).unwrap_or_default().to_lowercase();
        for item in arr(&shelf["contents"]) {
            let r = &item["musicResponsiveListItemRenderer"];
            if let Some(card) = parse_list_card(r) {
                match card.kind {
                    CardKind::Artist => page.artists.push(card),
                    CardKind::Album => page.albums.push(card),
                    CardKind::Playlist => page.playlists.push(card),
                    CardKind::Song => {}
                }
                continue;
            }
            if let Some(t) = parse_list_track(r) {
                if heading.contains("video") || t.is_video {
                    page.videos.push(t);
                } else {
                    page.songs.push(t);
                }
            }
        }
    }
}

fn parse_search_tracks(v: &Value) -> Vec<Track> {
    let sections = &v["contents"]["tabbedSearchResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    let mut tracks = Vec::new();
    for s in arr(sections) {
        for item in arr(&s["musicShelfRenderer"]["contents"]) {
            if let Some(t) = parse_list_track(&item["musicResponsiveListItemRenderer"]) {
                tracks.push(t);
            }
        }
    }
    tracks
}

fn parse_collection(v: &Value, id: &str, is_album: bool) -> CollectionPage {
    let two_col = &v["contents"]["twoColumnBrowseResultsRenderer"];
    let hdr = &two_col["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]["contents"][0]
        ["musicResponsiveHeaderRenderer"];
    let alt_hdr = &v["header"]["musicDetailHeaderRenderer"];
    let title = rebrand_text(
        &text(&hdr["title"])
            .or_else(|| text(&alt_hdr["title"]))
            .unwrap_or_else(|| if id == "LM" { "Bài hát đã thích".into() } else { String::new() }),
    );
    let subtitle = rebrand_text(
        &text(&hdr["subtitle"])
            .or_else(|| text(&alt_hdr["subtitle"]))
            .unwrap_or_default(),
    );
    let thumb = thumb_of(hdr);
    let thumb = if thumb.is_empty() { thumb_of(alt_hdr) } else { thumb };

    let mut tracks = Vec::new();
    let sec_list = &two_col["secondaryContents"]["sectionListRenderer"]["contents"];
    let fallback_list = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]
        ["tabRenderer"]["content"]["sectionListRenderer"]["contents"];
    for s in arr(sec_list).iter().chain(arr(fallback_list)) {
        for item in arr(&s["musicPlaylistShelfRenderer"]["contents"])
            .iter()
            .chain(arr(&s["musicShelfRenderer"]["contents"]))
        {
            if let Some(mut t) = parse_list_track(&item["musicResponsiveListItemRenderer"]) {
                if t.thumb.is_empty() {
                    t.thumb = thumb.clone();
                }
                tracks.push(t);
            }
        }
    }

    CollectionPage {
        id: id.to_owned(),
        title,
        subtitle,
        thumb,
        is_album,
        tracks,
    }
}

fn parse_artist(v: &Value, id: &str) -> ArtistDetailPage {
    let hdr = &v["header"]["musicImmersiveHeaderRenderer"];
    let alt_hdr = &v["header"]["musicVisualHeaderRenderer"];
    let name = text(&hdr["title"])
        .or_else(|| text(&alt_hdr["title"]))
        .unwrap_or_default();
    let description = text(&hdr["description"]);
    let subscribers = text(&hdr["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"]);
    let banner = thumb_of(hdr);
    let thumb = if !banner.is_empty() { banner.clone() } else { thumb_of(alt_hdr) };

    let mut page = ArtistDetailPage {
        id: id.to_owned(),
        name,
        description,
        subscribers,
        thumb,
        banner,
        ..Default::default()
    };

    let sections = &v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    for s in arr(sections) {
        if !s["musicShelfRenderer"].is_null() {
            for item in arr(&s["musicShelfRenderer"]["contents"]) {
                if let Some(t) = parse_list_track(&item["musicResponsiveListItemRenderer"]) {
                    page.top_songs.push(t);
                }
            }
        }
        let sh = &s["musicCarouselShelfRenderer"];
        if sh.is_null() {
            continue;
        }
        let title = text(&sh["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"])
            .unwrap_or_default()
            .to_lowercase();
        for item in arr(&sh["contents"]) {
            if let Some(c) = parse_two_row_card(&item["musicTwoRowItemRenderer"]) {
                if c.kind == CardKind::Artist {
                    page.related_artists.push(c);
                } else if title.contains("single") || title.contains("đĩa đơn") {
                    page.singles.push(c);
                } else {
                    page.albums.push(c);
                }
            }
        }
    }
    page
}

fn parse_radio(v: &Value) -> Vec<Track> {
    let contents = &v["contents"]["singleColumnMusicWatchNextResultsRenderer"]["tabbedRenderer"]
        ["watchNextTabbedResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]
        ["musicQueueRenderer"]["content"]["playlistPanelRenderer"]["contents"];
    let mut tracks = Vec::new();
    for item in arr(contents) {
        let r = &item["playlistPanelVideoRenderer"];
        let Some(id) = r["videoId"].as_str() else { continue };
        let Some(title) = text(&r["title"]) else { continue };
        let artist_text = text(&r["shortBylineText"]).unwrap_or_default();
        let duration_text = text(&r["lengthText"]).unwrap_or_default();
        let duration_secs = parse_duration_secs(&duration_text);
        let thumb = best_thumb(&r["thumbnail"]).unwrap_or_default();
        tracks.push(Track {
            id: id.to_owned(),
            title,
            artists: vec![ArtistRef { name: artist_text.clone(), id: None }],
            artist_text,
            duration_secs,
            duration_text,
            thumb,
            ..Default::default()
        });
    }
    tracks
}

// ------------------------------------------------------------------ YouTube Web Featured Shelves & All-Video Search

fn parse_yt_lockup(lm: &Value) -> Option<Card> {
    let cid = lm["contentId"].as_str()?;
    let ctype = lm["contentType"].as_str().unwrap_or("");
    let raw_title = lm["metadata"]["lockupMetadataViewModel"]["title"]["content"]
        .as_str()?
        .trim();
    if raw_title.is_empty() {
        return None;
    }
    let title = rebrand_text(raw_title);

    let img = &lm["contentImage"];
    let sources = img["thumbnailViewModel"]["image"]["sources"]
        .as_array()
        .or_else(|| {
            img["collectionThumbnailViewModel"]["primaryThumbnail"]["thumbnailViewModel"]["image"]
                ["sources"]
                .as_array()
        })?;
    let thumb = sources
        .iter()
        .max_by_key(|s| s["width"].as_u64().unwrap_or(0))
        .and_then(|s| s["url"].as_str())
        .map(str::to_owned)
        .unwrap_or_default();

    let mut badge_text: Option<String> = None;
    let overlays = img["thumbnailViewModel"]["overlays"]
        .as_array()
        .or_else(|| {
            img["collectionThumbnailViewModel"]["primaryThumbnail"]["thumbnailViewModel"]
                ["overlays"]
                .as_array()
        });
    if let Some(overlays) = overlays {
        for ov in overlays {
            if let Some(txt) = ov["thumbnailOverlayBadgeViewModel"]["thumbnailBadges"][0]
                ["thumbnailBadgeViewModel"]["text"]
                .as_str()
            {
                let t = txt.trim();
                if !t.is_empty() {
                    badge_text = Some(t.to_owned());
                }
            }
        }
    }

    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(rows) = lm["metadata"]["lockupMetadataViewModel"]["metadata"]
        ["contentMetadataViewModel"]["metadataRows"]
        .as_array()
    {
        for row in rows {
            for p in arr(&row["metadataParts"]) {
                if let Some(raw_txt) = p["text"]["content"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let lower = raw_txt.to_lowercase();
                    if lower.contains("xem toàn bộ danh sách")
                        || lower.contains("view full playlist")
                        || lower.contains("cập nhật")
                        || lower.contains("updated")
                    {
                        continue;
                    }
                    let txt = rebrand_text(raw_txt);
                    if !meta_parts.iter().any(|e| e.eq_ignore_ascii_case(&txt)) {
                        meta_parts.push(txt);
                    }
                }
            }
        }
    }

    let is_video = ctype == "LOCKUP_CONTENT_TYPE_VIDEO";
    if !is_video {
        if let Some(badge) = &badge_text {
            if !meta_parts.iter().any(|p| p == badge) {
                meta_parts.push(badge.clone());
            }
        }
    }
    let subtitle = if meta_parts.is_empty() {
        if is_video { "Video".to_owned() } else { "Danh sách phát".to_owned() }
    } else {
        meta_parts.join(" • ")
    };

    if is_video {
        let duration_secs = badge_text.as_deref().and_then(parse_duration_secs);
        let track = Track {
            id: cid.to_owned(),
            title: title.clone(),
            artist_text: subtitle.clone(),
            duration_secs,
            duration_text: badge_text.unwrap_or_default(),
            thumb: thumb.clone(),
            is_video: true,
            ..Default::default()
        };
        Some(Card {
            id: cid.to_owned(),
            kind: CardKind::Song,
            title,
            subtitle,
            thumb,
            round: false,
            wide: true,
            track: Some(track),
        })
    } else {
        Some(Card {
            id: cid.strip_prefix("VL").unwrap_or(cid).to_owned(),
            kind: CardKind::Playlist,
            title,
            subtitle,
            thumb,
            round: false,
            wide: false,
            track: None,
        })
    }
}

/// Parse the 2 featured shelves from YouTube's official Music channel (`UC-9-kyTW8ZkZNDHQJ6FgpwQ`):
/// "Những bản nhạc đình đám nhất hiện nay" & "Những bài hát mới và thịnh hành".
pub fn parse_youtube_featured_shelves(v: &Value) -> Vec<Shelf> {
    let tabs = arr(&v["contents"]["twoColumnBrowseResultsRenderer"]["tabs"]);
    let mut sections: Vec<&Value> = Vec::new();
    for tab in tabs {
        let contents = arr(&tab["tabRenderer"]["content"]["sectionListRenderer"]["contents"]);
        if !contents.is_empty() {
            sections.extend(contents.iter());
            break;
        }
    }
    let mut biggest_hits: Option<Shelf> = None;
    let mut new_trending: Option<Shelf> = None;

    for sec in sections {
        for item in arr(&sec["itemSectionRenderer"]["contents"]) {
            let shelf = &item["shelfRenderer"];
            if shelf.is_null() {
                continue;
            }
            let title = rebrand_text(&text(&shelf["title"]).unwrap_or_default());
            if title.is_empty() {
                continue;
            }
            let mut cards: Vec<Card> = Vec::new();
            let raw_items = arr(&shelf["content"]["horizontalListRenderer"]["items"])
                .iter()
                .chain(arr(&shelf["content"]["gridRenderer"]["items"]));
            for raw in raw_items {
                if !raw["lockupViewModel"].is_null() {
                    if let Some(c) = parse_yt_lockup(&raw["lockupViewModel"]) {
                        cards.push(c);
                    }
                } else if !raw["gridPlaylistRenderer"].is_null() {
                    let g = &raw["gridPlaylistRenderer"];
                    if let (Some(pid), Some(t)) = (g["playlistId"].as_str(), text(&g["title"])) {
                        let thumb = best_thumb(&g["thumbnail"]).unwrap_or_default();
                        let count = text(&g["videoCountShortText"]).unwrap_or_default();
                        let sub = if count.is_empty() { "Muziz".to_owned() } else { format!("Muziz • {count}") };
                        cards.push(Card {
                            id: pid.to_owned(),
                            kind: CardKind::Playlist,
                            title: rebrand_text(&t),
                            subtitle: sub,
                            thumb,
                            round: false,
                            wide: false,
                            track: None,
                        });
                    }
                }
            }
            if cards.is_empty() {
                continue;
            }
            let lower = title.to_lowercase();
            let is_hits = lower.contains("đình đám")
                || lower.contains("dinh dam")
                || lower.contains("biggest hits")
                || lower.contains("today's hits")
                || cards.iter().any(|c| {
                    c.title.eq_ignore_ascii_case("The Hit List")
                        || c.title.eq_ignore_ascii_case("Pop Certified")
                });
            let is_new_trending = lower.contains("mới và thịnh hành")
                || lower.contains("moi va thinh hanh")
                || lower.contains("new & trending")
                || lower.contains("new and trending")
                || cards.iter().any(|c| c.title.eq_ignore_ascii_case("RELEASED"));

            let make = |title: String, cards: Vec<Card>| Shelf {
                title,
                strapline: Some("MUZIZ".to_owned()),
                kind: ShelfKind::Cards { cards },
            };
            if is_hits && biggest_hits.is_none() {
                biggest_hits = Some(make(title, cards));
            } else if is_new_trending && new_trending.is_none() {
                new_trending = Some(make(title, cards));
            }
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

fn parse_yt_video_renderer(vr: &Value) -> Option<Track> {
    let id = vr["videoId"].as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let title = text(&vr["title"])?;
    let owner = text(&vr["ownerText"])
        .or_else(|| text(&vr["longBylineText"]))
        .or_else(|| text(&vr["shortBylineText"]))
        .unwrap_or_default();
    let owner_id = runs(&vr["ownerText"])
        .find_map(|r| browse_id(&r["navigationEndpoint"]));
    let duration_text = text(&vr["lengthText"]).unwrap_or_default();
    let duration_secs = parse_duration_secs(&duration_text);
    let plays_text = text(&vr["shortViewCountText"]).or_else(|| text(&vr["viewCountText"]));
    let thumb = best_thumb(&vr["thumbnail"])
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    let artists = if owner.is_empty() {
        Vec::new()
    } else {
        vec![ArtistRef { name: owner.clone(), id: owner_id }]
    };
    Some(Track {
        id: id.to_owned(),
        title,
        artists,
        artist_text: owner,
        album_name: None,
        album_id: None,
        duration_secs,
        duration_text,
        thumb,
        is_video: true,
        plays_text,
        explicit: false,
    })
}

/// Parse all-YouTube video search results (`videoRenderer` from `itemSectionRenderer` & nested shelves).
pub fn parse_youtube_web_videos(v: &Value, max: usize) -> Vec<Track> {
    let sections = arr(
        &v["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]["sectionListRenderer"]
            ["contents"],
    );
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_vr = |vr: &Value| {
        if out.len() >= max {
            return;
        }
        if let Some(t) = parse_yt_video_renderer(vr) {
            if seen.insert(t.id.clone()) {
                out.push(t);
            }
        }
    };
    for sec in sections {
        for item in arr(&sec["itemSectionRenderer"]["contents"]) {
            if !item["videoRenderer"].is_null() {
                push_vr(&item["videoRenderer"]);
            } else if !item["shelfRenderer"].is_null() {
                let c = &item["shelfRenderer"]["content"];
                for sub in arr(&c["verticalListRenderer"]["items"])
                    .iter()
                    .chain(arr(&c["horizontalListRenderer"]["items"]))
                    .chain(arr(&c["gridRenderer"]["items"]))
                {
                    if !sub["videoRenderer"].is_null() {
                        push_vr(&sub["videoRenderer"]);
                    }
                }
            }
        }
    }
    out
}

async fn fetch_youtube_web_videos(
    http: &reqwest::Client,
    query: &str,
    hl: &str,
    gl: &str,
) -> Vec<Track> {
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": YT_WEB_VER,
                "hl": hl,
                "gl": gl,
            }
        },
        "query": query,
    });
    let Ok(resp) = http
        .post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header("User-Agent", WEB_UA)
        .header("Cookie", "SOCS=CAISAiAD")
        .timeout(Duration::from_secs(6))
        .json(&body)
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(v) = resp.json::<Value>().await else {
        return Vec::new();
    };
    parse_youtube_web_videos(&v, 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_charts_countries_and_top_artists() {
        let payload = json!({
            "frameworkUpdates": {
                "entityBatchUpdate": {
                    "mutations": [
                        { "payload": { "musicFormBooleanChoice": { "id": "k_vn", "opaqueToken": "VN", "selected": true } } },
                        { "payload": { "musicFormBooleanChoice": { "id": "k_zz", "opaqueToken": "ZZ", "selected": false } } }
                    ]
                }
            },
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "subheaders": [{
                                                    "musicSideAlignedItemRenderer": {
                                                        "startItems": [{
                                                            "musicSortFilterButtonRenderer": {
                                                                "menu": {
                                                                    "musicMultiSelectMenuRenderer": {
                                                                        "options": [
                                                                            { "musicMultiSelectMenuItemRenderer": { "title": { "runs": [{ "text": "Việt Nam" }] }, "formItemEntityKey": "k_vn" } },
                                                                            { "musicMultiSelectMenuItemRenderer": { "title": { "runs": [{ "text": "Toàn cầu" }] }, "formItemEntityKey": "k_zz" } }
                                                                        ]
                                                                    }
                                                                }
                                                            }
                                                        }]
                                                    }
                                                }]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": {
                                                                "browseId": "UC1",
                                                                "browseEndpointContextSupportedConfigs": {
                                                                    "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ARTIST" }
                                                                }
                                                            }
                                                        },
                                                        "customIndexColumn": {
                                                            "musicCustomIndexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "1" }] },
                                                                "icon": { "iconType": "ARROW_DROP_UP" }
                                                            }
                                                        },
                                                        "flexColumns": [
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Dangrangto" }] } } },
                                                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "280 N người đăng ký" }] } } }
                                                        ]
                                                    }
                                                }]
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
        let charts = parse_charts(&payload, "VN");
        assert_eq!(charts.selected_country, "VN");
        assert_eq!(charts.countries.len(), 2);
        assert_eq!(charts.top_artists.len(), 1);
        assert_eq!(charts.top_artists[0].rank, 1);
        assert_eq!(charts.top_artists[0].trend, RankTrend::Up);
    }

    #[test]
    fn rebrand_replaces_youtube_music_only() {
        assert_eq!(rebrand_text("YouTube Music Global Charts"), "Muziz Global Charts");
        assert_eq!(rebrand_text("YOUTUBE MUSIC"), "MUZIZ");
        assert_eq!(rebrand_text("Youtube Music • 50 bài hát"), "Muziz • 50 bài hát");
        assert_eq!(rebrand_text("YouTube Video"), "YouTube Video");
    }

    #[test]
    fn parses_youtube_featured_shelves_and_rebrands_subtitles() {
        let raw = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "itemSectionRenderer": {
                                                "contents": [{
                                                    "shelfRenderer": {
                                                        "title": { "runs": [{ "text": "Những bản nhạc đình đám nhất hiện nay" }] },
                                                        "content": {
                                                            "horizontalListRenderer": {
                                                                "items": [{
                                                                    "lockupViewModel": {
                                                                        "contentId": "RDCLAK5uy_hits",
                                                                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                                                                        "contentImage": {
                                                                            "collectionThumbnailViewModel": {
                                                                                "primaryThumbnail": {
                                                                                    "thumbnailViewModel": {
                                                                                        "image": { "sources": [{ "url": "https://img/hit.jpg", "width": 1200 }] },
                                                                                        "overlays": [{ "thumbnailOverlayBadgeViewModel": { "thumbnailBadges": [{ "thumbnailBadgeViewModel": { "text": "60 bài hát" } }] } }]
                                                                                    }
                                                                                }
                                                                            }
                                                                        },
                                                                        "metadata": {
                                                                            "lockupMetadataViewModel": {
                                                                                "title": { "content": "The Hit List" },
                                                                                "metadata": {
                                                                                    "contentMetadataViewModel": {
                                                                                        "metadataRows": [
                                                                                            { "metadataParts": [{ "text": { "content": "YouTube Music" } }] },
                                                                                            { "metadataParts": [{ "text": { "content": "Cập nhật hôm nay" } }] }
                                                                                        ]
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }]
                                                            }
                                                        }
                                                    }
                                                }]
                                            }
                                        },
                                        {
                                            "itemSectionRenderer": {
                                                "contents": [{
                                                    "shelfRenderer": {
                                                        "title": { "runs": [{ "text": "Những bài hát mới và thịnh hành" }] },
                                                        "content": {
                                                            "horizontalListRenderer": {
                                                                "items": [{
                                                                    "lockupViewModel": {
                                                                        "contentId": "RDCLAK5uy_rel",
                                                                        "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST",
                                                                        "contentImage": {
                                                                            "thumbnailViewModel": {
                                                                                "image": { "sources": [{ "url": "https://img/rel.jpg", "width": 1200 }] },
                                                                                "overlays": [{ "thumbnailOverlayBadgeViewModel": { "thumbnailBadges": [{ "thumbnailBadgeViewModel": { "text": "51 bài hát" } }] } }]
                                                                            }
                                                                        },
                                                                        "metadata": {
                                                                            "lockupMetadataViewModel": {
                                                                                "title": { "content": "RELEASED" },
                                                                                "metadata": {
                                                                                    "contentMetadataViewModel": {
                                                                                        "metadataRows": [
                                                                                            { "metadataParts": [{ "text": { "content": "YouTube Music" } }] }
                                                                                        ]
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }]
                                                            }
                                                        }
                                                    }
                                                }]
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
        let shelves = parse_youtube_featured_shelves(&raw);
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[0].strapline.as_deref(), Some("MUZIZ"));
        let ShelfKind::Cards { cards: c0 } = &shelves[0].kind else { panic!("expected cards") };
        assert_eq!(c0[0].title, "The Hit List");
        assert_eq!(c0[0].subtitle, "Muziz • 60 bài hát");
        let ShelfKind::Cards { cards: c1 } = &shelves[1].kind else { panic!("expected cards") };
        assert_eq!(c1[0].title, "RELEASED");
        assert_eq!(c1[0].subtitle, "Muziz • 51 bài hát");
    }

    #[test]
    fn parses_all_youtube_web_videos() {
        let raw = json!({
            "contents": {
                "twoColumnSearchResultsRenderer": {
                    "primaryContents": {
                        "sectionListRenderer": {
                            "contents": [{
                                "itemSectionRenderer": {
                                    "contents": [
                                        {
                                            "videoRenderer": {
                                                "videoId": "vid_1",
                                                "title": { "runs": [{ "text": "Review MacBook Pro" }] },
                                                "ownerText": { "runs": [{ "text": "Duy Thẩm" }] },
                                                "lengthText": { "simpleText": "12:30" }
                                            }
                                        },
                                        {
                                            "shelfRenderer": {
                                                "content": {
                                                    "verticalListRenderer": {
                                                        "items": [{
                                                            "videoRenderer": {
                                                                "videoId": "vid_2",
                                                                "title": { "simpleText": "Podcast Đêm Khuya" },
                                                                "ownerText": { "simpleText": "Vietcetera" },
                                                                "lengthText": { "simpleText": "45:00" }
                                                            }
                                                        }]
                                                    }
                                                }
                                            }
                                        }
                                    ]
                                }
                            }]
                        }
                    }
                }
            }
        });
        let vids = parse_youtube_web_videos(&raw, 10);
        assert_eq!(vids.len(), 2);
        assert_eq!(vids[0].id, "vid_1");
        assert!(vids[0].is_video);
        assert_eq!(vids[0].duration_secs, Some(750));
        assert_eq!(vids[1].id, "vid_2");
        assert_eq!(vids[1].artist_text, "Vietcetera");
    }
}
