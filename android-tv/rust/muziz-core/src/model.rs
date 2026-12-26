use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArtistRef {
    pub name: String,
    pub id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub artist_text: String,
    pub album_name: Option<String>,
    pub album_id: Option<String>,
    pub duration_secs: Option<u32>,
    pub duration_text: String,
    pub thumb: String,
    pub is_video: bool,
    pub plays_text: Option<String>,
    pub explicit: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Song,
    Album,
    Playlist,
    Artist,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub kind: CardKind,
    pub title: String,
    pub subtitle: String,
    pub thumb: String,
    pub round: bool,
    pub wide: bool,
    pub track: Option<Track>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chip {
    pub title: String,
    pub params: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShelfKind {
    Songs { tracks: Vec<Track> },
    Cards { cards: Vec<Card> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shelf {
    pub title: String,
    pub strapline: Option<String>,
    pub kind: ShelfKind,
}

#[derive(Clone, Debug, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RankTrend {
    Up,
    Down,
    #[default]
    Neutral,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChartArtist {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub thumb: String,
    pub rank: u32,
    pub trend: RankTrend,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChartCountry {
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoodItem {
    pub title: String,
    pub params: String,
    pub color: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MoodGroup {
    pub title: String,
    pub items: Vec<MoodItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HomePage {
    pub chips: Vec<Chip>,
    pub shelves: Vec<Shelf>,
    pub top_artists: Vec<ChartArtist>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChartsPage {
    pub top_songs: Vec<Track>,
    pub top_artists: Vec<ChartArtist>,
    pub chart_playlists: Vec<Card>,
    pub selected_country: String,
    pub countries: Vec<ChartCountry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExplorePage {
    pub new_albums: Vec<Card>,
    #[serde(default)]
    pub new_videos: Vec<Card>,
    pub charts: ChartsPage,
    pub mood_groups: Vec<MoodGroup>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricMatch {
    pub track: Track,
    pub snippet: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchPage {
    pub query: String,
    pub mood_badge: Option<String>,
    pub lyric_matches: Vec<LyricMatch>,
    pub songs: Vec<Track>,
    pub videos: Vec<Track>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CollectionPage {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumb: String,
    pub is_album: bool,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtistDetailPage {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: Option<String>,
    pub thumb: String,
    pub banner: String,
    pub top_songs: Vec<Track>,
    pub albums: Vec<Card>,
    pub singles: Vec<Card>,
    pub related_artists: Vec<Card>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricWord {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LyricLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub words: Vec<LyricWord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LyricsResult {
    pub source: String,
    pub synced: bool,
    pub word_synced: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResolvedStream {
    pub video_id: String,
    pub audio_url: Option<String>,
    pub video_hls_url: Option<String>,
    pub video_mp4_url: Option<String>,
    pub user_agent: String,
    pub duration_ms: u64,
    pub loudness_db: Option<f32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AccountStatus {
    pub logged_in: bool,
    pub name: Option<String>,
    pub avatar: Option<String>,
}
