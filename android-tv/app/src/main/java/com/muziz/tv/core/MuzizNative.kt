package com.muziz.tv.core

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

object MuzizNative {
    init {
        System.loadLibrary("muziz_tv")
    }

    external fun setCookie(cookie: String?)
    external fun setLocale(hl: String, gl: String)
    external fun accountStatus(): String
    external fun getHome(moodParams: String?, chartCountry: String?): String
    external fun getExplore(country: String?): String
    external fun getCharts(country: String?): String
    external fun search(query: String): String
    external fun getCollection(id: String, isAlbum: Boolean): String
    external fun getLikedSongs(): String
    external fun getLibraryPlaylists(): String
    external fun setLike(videoId: String, liked: Boolean): String
    external fun getArtist(channelId: String): String
    external fun getMood(params: String): String
    external fun getRadio(videoId: String): String
    external fun resolveStream(videoId: String): String
    external fun getLyrics(title: String, artist: String, durationSecs: Int): String
}

class MuzizRepository(context: Context) {
    private val prefs = context.getSharedPreferences("muziz_tv_prefs", Context.MODE_PRIVATE)
    private val json = Json {
        ignoreUnknownKeys = true
        isLenient = true
        coerceInputValues = true
    }

    init {
        val savedCookie = prefs.getString(KEY_COOKIE, null)
        if (!savedCookie.isNullOrBlank()) {
            MuzizNative.setCookie(savedCookie)
        }
        MuzizNative.setLocale("vi", prefs.getString(KEY_CHART_COUNTRY, "VN") ?: "VN")
    }

    fun savedChartCountry(): String = prefs.getString(KEY_CHART_COUNTRY, "VN") ?: "VN"

    fun saveChartCountry(code: String) {
        prefs.edit().putString(KEY_CHART_COUNTRY, code).apply()
    }

    fun saveCookie(cookie: String?) {
        val trimmed = cookie?.trim().takeIf { !it.isNullOrEmpty() }
        prefs.edit().putString(KEY_COOKIE, trimmed).apply()
        MuzizNative.setCookie(trimmed)
    }

    fun getLocalLikedTracks(): List<Track> {
        val raw = prefs.getString(KEY_LOCAL_LIKES, null) ?: return emptyList()
        return runCatching { json.decodeFromString(ListSerializer(Track.serializer()), raw) }
            .getOrDefault(emptyList())
    }

    fun saveLocalLikedTracks(tracks: List<Track>) {
        val encoded = json.encodeToString(ListSerializer(Track.serializer()), tracks.take(500))
        prefs.edit().putString(KEY_LOCAL_LIKES, encoded).apply()
    }

    fun getSearchHistory(): List<String> {
        val raw = prefs.getString(KEY_SEARCH_HISTORY, null) ?: return emptyList()
        return runCatching { json.decodeFromString(ListSerializer(String.serializer()), raw) }
            .getOrDefault(emptyList())
            .take(10)
    }

    fun addSearchHistory(query: String): List<String> {
        val q = query.trim()
        if (q.isEmpty()) return getSearchHistory()
        val raw = prefs.getString(KEY_SEARCH_HISTORY, null)
        val existing = if (raw != null) {
            runCatching { json.decodeFromString(ListSerializer(String.serializer()), raw) }
                .getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val updated = (listOf(q) + existing.filterNot { it.equals(q, ignoreCase = true) }).take(30)
        prefs.edit()
            .putString(KEY_SEARCH_HISTORY, json.encodeToString(ListSerializer(String.serializer()), updated))
            .apply()
        return updated.take(10)
    }

    fun clearSearchHistory() {
        prefs.edit().remove(KEY_SEARCH_HISTORY).apply()
    }

    fun getMochiEnabled(): Boolean = prefs.getBoolean(KEY_MOCHI_ENABLED, true)

    fun setMochiEnabled(on: Boolean) {
        prefs.edit().putBoolean(KEY_MOCHI_ENABLED, on).apply()
    }

    fun getMochiEyeColor(): String = prefs.getString(KEY_MOCHI_EYE_COLOR, "gold") ?: "gold"

    fun setMochiEyeColor(key: String) {
        prefs.edit().putString(KEY_MOCHI_EYE_COLOR, key).apply()
    }

    fun getMochiFurSkin(): String = prefs.getString(KEY_MOCHI_FUR_SKIN, "black") ?: "black"

    fun setMochiFurSkin(key: String) {
        prefs.edit().putString(KEY_MOCHI_FUR_SKIN, key).apply()
    }

    private fun <T> decode(raw: String, serializer: KSerializer<T>): Result<T> {
        return runCatching {
            val env = json.decodeFromString(NativeEnvelope.serializer(serializer), raw)
            if (env.ok && env.data != null) {
                env.data
            } else {
                throw IllegalStateException(env.error ?: "Lỗi kết nối từ lõi Muziz")
            }
        }
    }

    suspend fun accountStatus(): AccountStatus = withContext(Dispatchers.IO) {
        decode(MuzizNative.accountStatus(), AccountStatus.serializer()).getOrDefault(AccountStatus())
    }

    suspend fun getHome(moodParams: String? = null, chartCountry: String? = savedChartCountry()): Result<HomePage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getHome(moodParams, chartCountry), HomePage.serializer())
        }

    suspend fun getExplore(country: String? = savedChartCountry()): Result<ExplorePage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getExplore(country), ExplorePage.serializer())
        }

    suspend fun getCharts(country: String): Result<ChartsPage> =
        withContext(Dispatchers.IO) {
            saveChartCountry(country)
            decode(MuzizNative.getCharts(country), ChartsPage.serializer())
        }

    suspend fun search(query: String): Result<SearchPage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.search(query), SearchPage.serializer())
        }

    suspend fun getCollection(id: String, isAlbum: Boolean): Result<CollectionPage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getCollection(id, isAlbum), CollectionPage.serializer())
        }

    suspend fun getLikedSongs(): Result<CollectionPage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getLikedSongs(), CollectionPage.serializer())
        }

    suspend fun getLibraryPlaylists(): Result<List<Card>> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getLibraryPlaylists(), ListSerializer(Card.serializer()))
        }

    suspend fun setLike(videoId: String, liked: Boolean): Result<Boolean> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.setLike(videoId, liked), Boolean.serializer())
        }

    suspend fun getArtist(channelId: String): Result<ArtistDetailPage> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getArtist(channelId), ArtistDetailPage.serializer())
        }

    suspend fun getMood(params: String): Result<List<Shelf>> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getMood(params), ListSerializer(Shelf.serializer()))
        }

    suspend fun getRadio(videoId: String): Result<List<Track>> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.getRadio(videoId), ListSerializer(Track.serializer()))
        }

    suspend fun resolveStream(videoId: String): Result<ResolvedStream> =
        withContext(Dispatchers.IO) {
            decode(MuzizNative.resolveStream(videoId), ResolvedStream.serializer())
        }

    suspend fun getLyrics(track: Track): LyricsResult? =
        withContext(Dispatchers.IO) {
            runCatching {
                val raw = MuzizNative.getLyrics(track.title, track.artistText, track.durationSecs ?: 0)
                val env = json.decodeFromString(NativeEnvelope.serializer(LyricsResult.serializer().nullable), raw)
                if (env.ok) env.data else null
            }.getOrNull()
        }

    companion object {
        private const val KEY_COOKIE = "ytm_cookie"
        private const val KEY_CHART_COUNTRY = "chart_country"
        private const val KEY_LOCAL_LIKES = "local_likes_v1"
        private const val KEY_SEARCH_HISTORY = "search_history_v1"
        private const val KEY_MOCHI_ENABLED = "mochi_enabled_v1"
        private const val KEY_MOCHI_EYE_COLOR = "mochi_eye_color_v1"
        private const val KEY_MOCHI_FUR_SKIN = "mochi_fur_skin_v1"
    }
}
