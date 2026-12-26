package com.muziz.tv.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class NativeEnvelope<T>(
    val ok: Boolean = false,
    val data: T? = null,
    val error: String? = null,
)

@Serializable
data class ArtistRef(
    val name: String = "",
    val id: String? = null,
)

@Serializable
data class Track(
    val id: String = "",
    val title: String = "",
    val artists: List<ArtistRef> = emptyList(),
    @SerialName("artist_text") val artistText: String = "",
    @SerialName("album_name") val albumName: String? = null,
    @SerialName("album_id") val albumId: String? = null,
    @SerialName("duration_secs") val durationSecs: Int? = null,
    @SerialName("duration_text") val durationText: String = "",
    val thumb: String = "",
    @SerialName("is_video") val isVideo: Boolean = false,
    @SerialName("plays_text") val playsText: String? = null,
    val explicit: Boolean = false,
)

@Serializable
enum class CardKind {
    @SerialName("song") SONG,
    @SerialName("album") ALBUM,
    @SerialName("playlist") PLAYLIST,
    @SerialName("artist") ARTIST,
}

@Serializable
data class Card(
    val id: String = "",
    val kind: CardKind = CardKind.PLAYLIST,
    val title: String = "",
    val subtitle: String = "",
    val thumb: String = "",
    val round: Boolean = false,
    val wide: Boolean = false,
    val track: Track? = null,
)

@Serializable
data class Chip(
    val title: String = "",
    val params: String = "",
    val selected: Boolean = false,
)

@Serializable
sealed class ShelfKind {
    @Serializable
    @SerialName("songs")
    data class Songs(val tracks: List<Track> = emptyList()) : ShelfKind()

    @Serializable
    @SerialName("cards")
    data class Cards(val cards: List<Card> = emptyList()) : ShelfKind()
}

@Serializable
data class Shelf(
    val title: String = "",
    val strapline: String? = null,
    val kind: ShelfKind,
)

@Serializable
enum class RankTrend {
    @SerialName("up") UP,
    @SerialName("down") DOWN,
    @SerialName("neutral") NEUTRAL,
}

@Serializable
data class ChartArtist(
    val id: String = "",
    val name: String = "",
    val subtitle: String = "",
    val thumb: String = "",
    val rank: Int = 1,
    val trend: RankTrend = RankTrend.NEUTRAL,
)

@Serializable
data class ChartCountry(
    val code: String = "",
    val name: String = "",
)

@Serializable
data class MoodItem(
    val title: String = "",
    val params: String = "",
    val color: Long = 0xFF7C3AED,
)

@Serializable
data class MoodGroup(
    val title: String = "",
    val items: List<MoodItem> = emptyList(),
)

@Serializable
data class HomePage(
    val chips: List<Chip> = emptyList(),
    val shelves: List<Shelf> = emptyList(),
    @SerialName("top_artists") val topArtists: List<ChartArtist> = emptyList(),
)

@Serializable
data class ChartsPage(
    @SerialName("top_songs") val topSongs: List<Track> = emptyList(),
    @SerialName("top_artists") val topArtists: List<ChartArtist> = emptyList(),
    @SerialName("chart_playlists") val chartPlaylists: List<Card> = emptyList(),
    @SerialName("selected_country") val selectedCountry: String = "VN",
    val countries: List<ChartCountry> = emptyList(),
)

@Serializable
data class ExplorePage(
    @SerialName("new_albums") val newAlbums: List<Card> = emptyList(),
    @SerialName("new_videos") val newVideos: List<Card> = emptyList(),
    val charts: ChartsPage = ChartsPage(),
    @SerialName("mood_groups") val moodGroups: List<MoodGroup> = emptyList(),
)

@Serializable
data class LyricMatch(
    val track: Track,
    val snippet: String = "",
)

@Serializable
data class SearchPage(
    val query: String = "",
    @SerialName("mood_badge") val moodBadge: String? = null,
    @SerialName("lyric_matches") val lyricMatches: List<LyricMatch> = emptyList(),
    val songs: List<Track> = emptyList(),
    val videos: List<Track> = emptyList(),
    val artists: List<Card> = emptyList(),
    val albums: List<Card> = emptyList(),
    val playlists: List<Card> = emptyList(),
)

@Serializable
data class CollectionPage(
    val id: String = "",
    val title: String = "",
    val subtitle: String = "",
    val thumb: String = "",
    @SerialName("is_album") val isAlbum: Boolean = false,
    val tracks: List<Track> = emptyList(),
)

@Serializable
data class ArtistDetailPage(
    val id: String = "",
    val name: String = "",
    val description: String? = null,
    val subscribers: String? = null,
    val thumb: String = "",
    val banner: String = "",
    @SerialName("top_songs") val topSongs: List<Track> = emptyList(),
    val albums: List<Card> = emptyList(),
    val singles: List<Card> = emptyList(),
    @SerialName("related_artists") val relatedArtists: List<Card> = emptyList(),
)

@Serializable
data class LyricWord(
    @SerialName("start_ms") val startMs: Long = 0L,
    @SerialName("end_ms") val endMs: Long = 0L,
    val text: String = "",
)

@Serializable
data class LyricLine(
    @SerialName("start_ms") val startMs: Long = 0L,
    @SerialName("end_ms") val endMs: Long = 0L,
    val text: String = "",
    val words: List<LyricWord> = emptyList(),
)

@Serializable
data class LyricsResult(
    val source: String = "",
    val synced: Boolean = false,
    @SerialName("word_synced") val wordSynced: Boolean = false,
    val lines: List<LyricLine> = emptyList(),
)

@Serializable
data class ResolvedStream(
    @SerialName("video_id") val videoId: String = "",
    @SerialName("audio_url") val audioUrl: String? = null,
    @SerialName("video_hls_url") val videoHlsUrl: String? = null,
    @SerialName("video_mp4_url") val videoMp4Url: String? = null,
    @SerialName("user_agent") val userAgent: String = "",
    @SerialName("duration_ms") val durationMs: Long = 0L,
    @SerialName("loudness_db") val loudnessDb: Float? = null,
)

@Serializable
data class AccountStatus(
    @SerialName("logged_in") val loggedIn: Boolean = false,
    val name: String? = null,
    val avatar: String? = null,
)
