package com.muziz.tv

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.muziz.tv.core.AccountStatus
import com.muziz.tv.core.ArtistDetailPage
import com.muziz.tv.core.Card
import com.muziz.tv.core.CardKind
import com.muziz.tv.core.CollectionPage
import com.muziz.tv.core.ExplorePage
import com.muziz.tv.core.HomePage
import com.muziz.tv.core.LanPairingServer
import com.muziz.tv.core.MuzizRepository
import com.muziz.tv.core.SearchPage
import com.muziz.tv.core.Track
import com.muziz.tv.player.MuzizPlayerManager
import com.muziz.tv.ui.components.MiniNowPlayingBar
import com.muziz.tv.ui.components.MochiEyeColor
import com.muziz.tv.ui.components.MochiFurSkin
import com.muziz.tv.ui.components.TvNavigationRail
import com.muziz.tv.ui.components.TvTab
import com.muziz.tv.ui.screens.ArtistDetailScreen
import com.muziz.tv.ui.screens.CollectionDetailScreen
import com.muziz.tv.ui.screens.ExploreScreen
import com.muziz.tv.ui.screens.HomeScreen
import com.muziz.tv.ui.screens.LibraryScreen
import com.muziz.tv.ui.screens.NowPlayingScreen
import com.muziz.tv.ui.screens.SearchScreen
import com.muziz.tv.ui.screens.SettingsScreen
import com.muziz.tv.ui.theme.AdaptiveLiquidGlassBackdrop
import com.muziz.tv.ui.theme.MuzizTvTheme
import kotlinx.coroutines.launch

private sealed interface DetailRoute {
    data class Artist(val id: String) : DetailRoute
    data class Collection(val id: String, val isAlbum: Boolean) : DetailRoute
}

class MainActivity : ComponentActivity() {
    private lateinit var repo: MuzizRepository
    private lateinit var player: MuzizPlayerManager
    private var pairingServer: LanPairingServer? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        repo = MuzizRepository(applicationContext)
        player = MuzizPlayerManager(applicationContext, repo)

        setContent {
            MuzizTvApp(repo = repo, player = player) { onCookie ->
                pairingServer?.stop()
                val srv = LanPairingServer(onCookieReceived = onCookie)
                pairingServer = srv
                srv.start()
            }
        }
    }

    override fun onDestroy() {
        pairingServer?.stop()
        player.release()
        super.onDestroy()
    }
}

@Composable
private fun MuzizTvApp(
    repo: MuzizRepository,
    player: MuzizPlayerManager,
    startPairingServer: ((String) -> Unit) -> String,
) {
    val scope = rememberCoroutineScope()
    val playback by player.state.collectAsState()

    var selectedTab by remember { mutableStateOf(TvTab.HOME) }
    var detailRoute by remember { mutableStateOf<DetailRoute?>(null) }
    var showNowPlaying by remember { mutableStateOf(false) }

    var homePage by remember { mutableStateOf<HomePage?>(null) }
    var homeLoading by remember { mutableStateOf(true) }

    var explorePage by remember { mutableStateOf<ExplorePage?>(null) }
    var exploreLoading by remember { mutableStateOf(false) }
    var chartsLoading by remember { mutableStateOf(false) }

    var searchQuery by remember { mutableStateOf("") }
    var searchPage by remember { mutableStateOf<SearchPage?>(null) }
    var searchHistory by remember { mutableStateOf(repo.getSearchHistory()) }
    var searchLoading by remember { mutableStateOf(false) }

    var artistDetail by remember { mutableStateOf<ArtistDetailPage?>(null) }
    var artistLoading by remember { mutableStateOf(false) }
    var collectionDetail by remember { mutableStateOf<CollectionPage?>(null) }
    var collectionLoading by remember { mutableStateOf(false) }

    var account by remember { mutableStateOf(AccountStatus()) }
    var likedTracks by remember { mutableStateOf(repo.getLocalLikedTracks()) }
    var libraryPlaylists by remember { mutableStateOf<List<Card>>(emptyList()) }
    var syncingLiked by remember { mutableStateOf(false) }
    var pairingUrl by remember { mutableStateOf("") }
    var mochiEnabled by remember { mutableStateOf(repo.getMochiEnabled()) }
    var mochiEyeColor by remember { mutableStateOf(MochiEyeColor.fromKey(repo.getMochiEyeColor())) }
    var mochiFurSkin by remember { mutableStateOf(MochiFurSkin.fromKey(repo.getMochiFurSkin())) }

    val likedIds = remember(likedTracks) { likedTracks.map { it.id }.toSet() }

    fun syncLikedFromYouTube() {
        scope.launch {
            syncingLiked = true
            account = repo.accountStatus()
            val remote = repo.getLikedSongs().getOrNull()?.tracks.orEmpty()
            val local = repo.getLocalLikedTracks()
            val merged = (remote + local).distinctBy { it.id }
            likedTracks = merged
            libraryPlaylists = repo.getLibraryPlaylists().getOrDefault(emptyList())
            syncingLiked = false
        }
    }

    fun toggleLike(track: Track) {
        val nowLiked = track.id !in likedIds
        val updated = if (nowLiked) {
            listOf(track) + likedTracks.filterNot { it.id == track.id }
        } else {
            likedTracks.filterNot { it.id == track.id }
        }
        likedTracks = updated
        repo.saveLocalLikedTracks(updated)
        if (account.loggedIn) {
            scope.launch { repo.setLike(track.id, nowLiked) }
        }
    }

    fun openArtist(id: String) {
        detailRoute = DetailRoute.Artist(id)
        artistDetail = null
        artistLoading = true
        scope.launch {
            artistDetail = repo.getArtist(id).getOrNull()
            artistLoading = false
        }
    }

    fun openCollection(id: String, isAlbum: Boolean) {
        detailRoute = DetailRoute.Collection(id, isAlbum)
        collectionDetail = null
        collectionLoading = true
        scope.launch {
            collectionDetail = repo.getCollection(id, isAlbum).getOrNull()
            collectionLoading = false
        }
    }

    fun openCard(card: Card) {
        when (card.kind) {
            CardKind.SONG -> {
                val track = card.track ?: Track(id = card.id, title = card.title, artistText = card.subtitle, thumb = card.thumb)
                player.playTrack(track)
                showNowPlaying = true
            }
            CardKind.ARTIST -> openArtist(card.id)
            CardKind.ALBUM -> openCollection(card.id, isAlbum = true)
            CardKind.PLAYLIST -> openCollection(card.id, isAlbum = false)
        }
    }

    // Boot: load Home, warm Explore, sync Account & start LAN pairing server
    LaunchedEffect(Unit) {
        pairingUrl = startPairingServer { cookie ->
            repo.saveCookie(cookie)
            syncLikedFromYouTube()
            scope.launch {
                homePage = repo.getHome().getOrNull() ?: homePage
            }
        }
        launch {
            homeLoading = true
            homePage = repo.getHome().getOrNull()
            homeLoading = false
        }
        launch {
            exploreLoading = true
            explorePage = repo.getExplore().getOrNull()
            exploreLoading = false
        }
        syncLikedFromYouTube()
    }

    BackHandler(enabled = showNowPlaying || detailRoute != null) {
        when {
            showNowPlaying -> showNowPlaying = false
            detailRoute != null -> detailRoute = null
        }
    }

    MuzizTvTheme(accent = playback.accentColor) {
        if (showNowPlaying) {
            NowPlayingScreen(
                playback = playback,
                exoPlayer = player.exoPlayer,
                isLiked = playback.currentTrack?.id in likedIds,
                mochiEnabled = mochiEnabled,
                mochiEyeColor = mochiEyeColor,
                mochiFurSkin = mochiFurSkin,
                onBack = { showNowPlaying = false },
                onTogglePlay = { player.togglePlayPause() },
                onNext = { player.skipNext() },
                onPrevious = { player.skipPrevious() },
                onSeekBy = { player.seekBy(it) },
                onSetMode = { player.setMode(it) },
                onCycleSing = { player.cycleSingPreset() },
                onToggleLike = { playback.currentTrack?.let(::toggleLike) },
            )
        } else {
            AdaptiveLiquidGlassBackdrop(
                posterUrl = playback.currentTrack?.thumb,
                accent = playback.accentColor,
                secondaryAccent = playback.secondaryAccent,
            ) {
                Row(modifier = Modifier.fillMaxSize()) {
                    TvNavigationRail(
                        selectedTab = selectedTab,
                        accent = playback.accentColor,
                        isPlaying = playback.isPlaying,
                        mochiEnabled = mochiEnabled,
                        mochiEyeColor = mochiEyeColor,
                        mochiFurSkin = mochiFurSkin,
                        trackTitle = playback.currentTrack?.title.orEmpty(),
                        artistText = playback.currentTrack?.artistText.orEmpty(),
                        onSelect = { tab ->
                            detailRoute = null
                            selectedTab = tab
                            if (tab == TvTab.EXPLORE && explorePage == null) {
                                scope.launch {
                                    exploreLoading = true
                                    explorePage = repo.getExplore().getOrNull()
                                    exploreLoading = false
                                }
                            } else if (tab == TvTab.LIBRARY) {
                                syncLikedFromYouTube()
                            }
                        },
                        onOpenNowPlaying = { showNowPlaying = true },
                    )

                    Column(modifier = Modifier.weight(1f)) {
                        Box(modifier = Modifier.weight(1f)) {
                            when (val route = detailRoute) {
                                is DetailRoute.Artist -> ArtistDetailScreen(
                                    artist = artistDetail,
                                    loading = artistLoading,
                                    accent = playback.accentColor,
                                    currentTrackId = playback.currentTrack?.id,
                                    likedIds = likedIds,
                                    onBack = { detailRoute = null },
                                    onPlayTrack = { t, list, idx ->
                                        player.playTrack(t, list, idx)
                                        showNowPlaying = true
                                    },
                                    onOpenCard = ::openCard,
                                    onToggleLike = ::toggleLike,
                                )
                                is DetailRoute.Collection -> CollectionDetailScreen(
                                    collection = collectionDetail,
                                    loading = collectionLoading,
                                    accent = playback.accentColor,
                                    currentTrackId = playback.currentTrack?.id,
                                    likedIds = likedIds,
                                    onBack = { detailRoute = null },
                                    onPlayTrack = { t, list, idx ->
                                        player.playTrack(t, list, idx)
                                        showNowPlaying = true
                                    },
                                    onToggleLike = ::toggleLike,
                                )
                                null -> when (selectedTab) {
                                    TvTab.HOME -> HomeScreen(
                                        home = homePage,
                                        loading = homeLoading,
                                        accent = playback.accentColor,
                                        currentTrackId = playback.currentTrack?.id,
                                        likedIds = likedIds,
                                        onSelectChip = { params ->
                                            scope.launch {
                                                homeLoading = true
                                                homePage = repo.getHome(moodParams = params).getOrNull() ?: homePage
                                                homeLoading = false
                                            }
                                        },
                                        onPlayTrack = { t, list, idx ->
                                            player.playTrack(t, list, idx)
                                            showNowPlaying = true
                                        },
                                        onOpenCard = ::openCard,
                                        onOpenArtist = ::openArtist,
                                        onToggleLike = ::toggleLike,
                                    )
                                    TvTab.EXPLORE -> ExploreScreen(
                                        explore = explorePage,
                                        loading = exploreLoading,
                                        chartsLoading = chartsLoading,
                                        accent = playback.accentColor,
                                        currentTrackId = playback.currentTrack?.id,
                                        likedIds = likedIds,
                                        onSelectCountry = { code ->
                                            scope.launch {
                                                chartsLoading = true
                                                val newCharts = repo.getCharts(code).getOrNull()
                                                if (newCharts != null) {
                                                    explorePage = explorePage?.copy(charts = newCharts)
                                                    homePage = homePage?.copy(topArtists = newCharts.topArtists)
                                                }
                                                chartsLoading = false
                                            }
                                        },
                                        onPlayTrack = { t, list, idx ->
                                            player.playTrack(t, list, idx)
                                            showNowPlaying = true
                                        },
                                        onOpenCard = ::openCard,
                                        onOpenArtist = ::openArtist,
                                        onToggleLike = ::toggleLike,
                                    )
                                    TvTab.SEARCH -> SearchScreen(
                                        query = searchQuery,
                                        result = searchPage,
                                        history = searchHistory,
                                        loading = searchLoading,
                                        accent = playback.accentColor,
                                        currentTrackId = playback.currentTrack?.id,
                                        likedIds = likedIds,
                                        onQueryChange = { searchQuery = it },
                                        onSubmit = { q ->
                                            val trimmed = q.trim()
                                            if (trimmed.isNotEmpty()) {
                                                searchHistory = repo.addSearchHistory(trimmed)
                                            }
                                            scope.launch {
                                                searchLoading = true
                                                searchPage = repo.search(q).getOrNull()
                                                searchLoading = false
                                            }
                                        },
                                        onClearHistory = {
                                            repo.clearSearchHistory()
                                            searchHistory = emptyList()
                                        },
                                        onPlayTrack = { t, list, idx ->
                                            player.playTrack(t, list, idx)
                                            showNowPlaying = true
                                        },
                                        onPlayVideo = { v, list, idx ->
                                            player.playTrack(v, list, idx, preferVideo = true)
                                            showNowPlaying = true
                                        },
                                        onOpenCard = ::openCard,
                                        onToggleLike = ::toggleLike,
                                    )
                                    TvTab.LIBRARY -> LibraryScreen(
                                        likedTracks = likedTracks,
                                        playlists = libraryPlaylists,
                                        syncing = syncingLiked,
                                        loggedIn = account.loggedIn,
                                        accent = playback.accentColor,
                                        currentTrackId = playback.currentTrack?.id,
                                        likedIds = likedIds,
                                        onSyncLiked = ::syncLikedFromYouTube,
                                        onPlayAll = { list, shuffle ->
                                            val q = if (shuffle) list.shuffled() else list
                                            if (q.isNotEmpty()) {
                                                player.playTrack(q.first(), q, 0)
                                                showNowPlaying = true
                                            }
                                        },
                                        onPlayTrack = { t, list, idx ->
                                            player.playTrack(t, list, idx)
                                            showNowPlaying = true
                                        },
                                        onOpenCard = ::openCard,
                                        onToggleLike = ::toggleLike,
                                        onGoLogin = { selectedTab = TvTab.SETTINGS },
                                    )
                                    TvTab.SETTINGS -> SettingsScreen(
                                        account = account,
                                        pairingUrl = pairingUrl,
                                        accent = playback.accentColor,
                                        mochiEnabled = mochiEnabled,
                                        mochiEyeColor = mochiEyeColor,
                                        mochiFurSkin = mochiFurSkin,
                                        onToggleMochi = {
                                            mochiEnabled = !mochiEnabled
                                            repo.setMochiEnabled(mochiEnabled)
                                        },
                                        onSelectMochiEye = { ec ->
                                            mochiEyeColor = ec
                                            repo.setMochiEyeColor(ec.key)
                                        },
                                        onSelectMochiFur = { skin ->
                                            mochiFurSkin = skin
                                            repo.setMochiFurSkin(skin.key)
                                        },
                                        onLogout = {
                                            repo.saveCookie(null)
                                            account = AccountStatus()
                                            libraryPlaylists = emptyList()
                                        },
                                    )
                                }
                            }
                        }

                        MiniNowPlayingBar(
                            playback = playback,
                            mochiEnabled = mochiEnabled,
                            mochiEyeColor = mochiEyeColor,
                            mochiFurSkin = mochiFurSkin,
                            onOpenFullscreen = { showNowPlaying = true },
                            onTogglePlay = { player.togglePlayPause() },
                        )
                    }
                }
            }
        }
    }
}
