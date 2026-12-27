package com.muziz.tv.ui.screens

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import com.muziz.tv.core.AccountStatus
import com.muziz.tv.core.ArtistDetailPage
import com.muziz.tv.core.Card
import com.muziz.tv.core.ChartCountry
import com.muziz.tv.core.CollectionPage
import com.muziz.tv.core.ExplorePage
import com.muziz.tv.core.HomePage
import com.muziz.tv.core.SearchPage
import com.muziz.tv.core.Shelf
import com.muziz.tv.core.ShelfKind
import com.muziz.tv.core.Track
import com.muziz.tv.ui.components.MochiEyeColor
import com.muziz.tv.ui.components.MochiFurSkin
import com.muziz.tv.ui.components.MochiTvMascot
import com.muziz.tv.ui.components.PosterCard
import com.muziz.tv.ui.components.SectionHeader
import com.muziz.tv.ui.components.TopArtistsShelf
import com.muziz.tv.ui.components.TrackRowItem
import com.muziz.tv.ui.theme.MuzizColors
import com.muziz.tv.ui.theme.tvGlassCard

@Composable
fun HomeScreen(
    home: HomePage?,
    loading: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onSelectChip: (String?) -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onOpenArtist: (String) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    if (loading && home == null) {
        LoadingCenter(accent, "Đang tải Trang chủ Muziz...")
        return
    }
    val page = home ?: return
    val insertAfter = if (page.shelves.size <= 1) page.shelves.size else (page.shelves.size / 2).coerceIn(1, 3)

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 20.dp, bottom = 100.dp),
    ) {
        if (page.chips.isNotEmpty()) {
            item("chips") {
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 28.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    items(page.chips) { chip ->
                        Box(
                            modifier = Modifier
                                .tvGlassCard(
                                    accent = accent,
                                    shape = RoundedCornerShape(999.dp),
                                    baseFill = if (chip.selected) accent.copy(alpha = 0.42f) else MuzizColors.GlassTier2,
                                    onClick = { onSelectChip(if (chip.selected) null else chip.params) },
                                )
                                .padding(horizontal = 18.dp, vertical = 9.dp),
                        ) {
                            Text(chip.title, color = Color.White, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
        }

        page.shelves.forEachIndexed { idx, shelf ->
            item("shelf_$idx") {
                ShelfBlock(
                    shelf = shelf,
                    accent = accent,
                    currentTrackId = currentTrackId,
                    likedIds = likedIds,
                    onPlayTrack = onPlayTrack,
                    onOpenCard = onOpenCard,
                    onToggleLike = onToggleLike,
                )
            }
            if (idx + 1 == insertAfter && page.topArtists.isNotEmpty()) {
                item("home_top_artists") {
                    TopArtistsShelf(
                        title = "Nghệ sĩ hàng đầu",
                        artists = page.topArtists,
                        accent = accent,
                        onOpenArtist = onOpenArtist,
                    )
                }
            }
        }
    }
}

@Composable
fun ExploreScreen(
    explore: ExplorePage?,
    loading: Boolean,
    chartsLoading: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onSelectCountry: (String) -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onOpenArtist: (String) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    if (loading && explore == null) {
        LoadingCenter(accent, "Đang tải Khám phá & Bảng xếp hạng...")
        return
    }
    val page = explore ?: return
    var showCountryDialog by remember { mutableStateOf(false) }

    Box(modifier = Modifier.fillMaxSize()) {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(top = 20.dp, bottom = 100.dp),
        ) {
            // BIỂU ĐỒ header with right-aligned Region Selector Pill on the same line
            item("charts_header") {
                val activeName = page.charts.countries
                    .firstOrNull { it.code.equals(page.charts.selectedCountry, ignoreCase = true) }
                    ?.name
                    ?: if (page.charts.selectedCountry.equals("ZZ", ignoreCase = true)) "Toàn cầu" else page.charts.selectedCountry
                SectionHeader(
                    title = "Biểu đồ",
                    trailing = {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .tvGlassCard(
                                    accent = accent,
                                    shape = RoundedCornerShape(999.dp),
                                    baseFill = MuzizColors.GlassTier3,
                                    onClick = { showCountryDialog = true },
                                )
                                .padding(horizontal = 18.dp, vertical = 9.dp),
                        ) {
                            Text(
                                text = if (chartsLoading) "$activeName • Đang tải..." else activeName,
                                color = Color.White,
                                fontSize = 13.5.sp,
                                fontWeight = FontWeight.SemiBold,
                            )
                            Spacer(Modifier.width(6.dp))
                            Icon(Icons.Rounded.KeyboardArrowDown, contentDescription = null, tint = Color.White, modifier = Modifier.size(18.dp))
                        }
                    },
                )
            }

            if (page.charts.topSongs.isNotEmpty()) {
                item("top_songs") {
                    ShelfBlock(
                        shelf = Shelf("Bài hát hàng đầu", null, ShelfKind.Songs(page.charts.topSongs)),
                        accent = accent,
                        currentTrackId = currentTrackId,
                        likedIds = likedIds,
                        onPlayTrack = onPlayTrack,
                        onOpenCard = onOpenCard,
                        onToggleLike = onToggleLike,
                    )
                }
            }

            if (page.charts.topArtists.isNotEmpty()) {
                item("explore_top_artists") {
                    TopArtistsShelf(
                        title = "Nghệ sĩ hàng đầu",
                        artists = page.charts.topArtists,
                        accent = accent,
                        onOpenArtist = onOpenArtist,
                    )
                }
            }

            if (page.charts.chartPlaylists.isNotEmpty()) {
                item("chart_playlists") {
                    SectionHeader("Bảng xếp hạng video")
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 28.dp),
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        items(page.charts.chartPlaylists) { c ->
                            PosterCard(c, accent) { onOpenCard(c) }
                        }
                    }
                    Spacer(Modifier.height(16.dp))
                }
            }

            if (page.newAlbums.isNotEmpty()) {
                item("new_singles_albums") {
                    SectionHeader("Đĩa nhạc đơn và nhạc mới")
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 28.dp),
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        items(page.newAlbums) { c ->
                            PosterCard(c, accent) { onOpenCard(c) }
                        }
                    }
                    Spacer(Modifier.height(16.dp))
                }
            }

            if (page.newVideos.isNotEmpty()) {
                item("new_music_videos") {
                    SectionHeader("Video nhạc mới")
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 28.dp),
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                    ) {
                        items(page.newVideos) { c ->
                            PosterCard(c, accent) { onOpenCard(c) }
                        }
                    }
                    Spacer(Modifier.height(16.dp))
                }
            }

            page.moodGroups.forEachIndexed { gi, group ->
                item("mood_group_$gi") {
                    SectionHeader(group.title.ifBlank { "Tâm trạng & Thể loại" })
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 28.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        items(group.items) { m ->
                            val swatch = Color((m.color or 0xFF000000L).toInt())
                            Box(
                                contentAlignment = Alignment.BottomStart,
                                modifier = Modifier
                                    .width(180.dp)
                                    .height(82.dp)
                                    .tvGlassCard(
                                        accent = swatch,
                                        shape = RoundedCornerShape(16.dp),
                                        baseFill = swatch.copy(alpha = 0.24f),
                                        onClick = { onOpenCard(Card(id = m.params, title = m.title, subtitle = "mood")) },
                                    )
                                    .padding(14.dp),
                            ) {
                                Text(m.title, color = Color.White, fontSize = 14.5.sp, fontWeight = FontWeight.Bold, maxLines = 2)
                            }
                        }
                    }
                    Spacer(Modifier.height(14.dp))
                }
            }
        }

        if (showCountryDialog) {
            CountryPickerOverlay(
                countries = page.charts.countries,
                selectedCode = page.charts.selectedCountry,
                accent = accent,
                onPick = { code ->
                    showCountryDialog = false
                    onSelectCountry(code)
                },
                onDismiss = { showCountryDialog = false },
            )
        }
    }
}

@Composable
private fun CountryPickerOverlay(
    countries: List<ChartCountry>,
    selectedCode: String,
    accent: Color,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xBB05050A)),
    ) {
        Column(
            modifier = Modifier
                .width(420.dp)
                .height(480.dp)
                .clip(RoundedCornerShape(24.dp))
                .background(MuzizColors.GlassTier3)
                .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(24.dp))
                .padding(22.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Chọn khu vực bảng xếp hạng", color = Color.White, fontSize = 18.sp, fontWeight = FontWeight.Bold)
                Box(
                    modifier = Modifier
                        .tvGlassCard(accent = accent, shape = RoundedCornerShape(999.dp), onClick = onDismiss)
                        .padding(horizontal = 14.dp, vertical = 6.dp),
                ) {
                    Text("Đóng", color = Color.White, fontSize = 13.sp)
                }
            }
            Spacer(Modifier.height(14.dp))
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(countries) { c ->
                    val sel = c.code.equals(selectedCode, ignoreCase = true)
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                        modifier = Modifier
                            .fillMaxWidth()
                            .tvGlassCard(
                                accent = accent,
                                shape = RoundedCornerShape(12.dp),
                                baseFill = if (sel) accent.copy(alpha = 0.28f) else MuzizColors.GlassTier2,
                                focusScale = 1.02f,
                                onClick = { onPick(c.code) },
                            )
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                    ) {
                        Text(c.name, color = Color.White, fontSize = 14.5.sp, fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium)
                        if (sel) {
                            Icon(Icons.Rounded.Check, contentDescription = null, tint = accent, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun SearchScreen(
    query: String,
    result: SearchPage?,
    history: List<String>,
    loading: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onQueryChange: (String) -> Unit,
    onSubmit: (String) -> Unit,
    onClearHistory: () -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onPlayVideo: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    val moodPresets = listOf("Nhạc buồn trời mưa", "Chill đêm khuya", "Nhạc không lời tập trung", "Remix tập gym", "Sơn Tùng M-TP", "Dangrangto")
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 28.dp, vertical = 22.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item("search_bar") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(
                    value = query,
                    onValueChange = onQueryChange,
                    placeholder = { Text("Tìm tên bài hát, ca sĩ, một câu lời hoặc tâm trạng...", color = MuzizColors.TextSecondary) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { onSubmit(query) }),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedTextColor = Color.White,
                        unfocusedTextColor = Color.White,
                        focusedBorderColor = accent,
                        unfocusedBorderColor = MuzizColors.SpecularRim,
                        focusedContainerColor = MuzizColors.GlassTier2,
                        unfocusedContainerColor = MuzizColors.GlassTier2,
                    ),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.weight(1f),
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .tvGlassCard(accent = accent, shape = RoundedCornerShape(16.dp), baseFill = accent, onClick = { onSubmit(query) })
                        .padding(horizontal = 20.dp, vertical = 16.dp),
                ) {
                    Icon(Icons.Rounded.Search, contentDescription = null, tint = Color.White)
                    Spacer(Modifier.width(8.dp))
                    Text("Tìm", color = Color.White, fontWeight = FontWeight.Bold)
                }
            }
        }

        item("quick_moods") {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(moodPresets) { preset ->
                    Box(
                        modifier = Modifier
                            .tvGlassCard(accent = accent, shape = RoundedCornerShape(999.dp), onClick = {
                                onQueryChange(preset)
                                onSubmit(preset)
                            })
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        Text(preset, color = MuzizColors.TextPrimary, fontSize = 13.sp)
                    }
                }
            }
        }

        if (history.isNotEmpty()) {
            item("search_history") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("TÌM KIẾM GẦN ĐÂY", color = MuzizColors.TextSecondary, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                        ActionButton("Xóa tất cả", Icons.Rounded.DeleteOutline, accent, false, onClearHistory)
                    }
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        items(history) { itemQuery ->
                            Box(
                                modifier = Modifier
                                    .tvGlassCard(accent = accent, shape = RoundedCornerShape(999.dp), onClick = {
                                        onQueryChange(itemQuery)
                                        onSubmit(itemQuery)
                                    })
                                    .padding(horizontal = 16.dp, vertical = 8.dp),
                            ) {
                                Text(itemQuery, color = Color.White, fontSize = 13.sp)
                            }
                        }
                    }
                }
            }
        }

        if (loading) {
            item("loading") { LoadingCenter(accent, "Đang tìm kiếm thông minh...") }
        } else if (result != null) {
            if (!result.moodBadge.isNullOrBlank()) {
                item("mood_badge") {
                    Text(result.moodBadge, color = accent, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                }
            }
            if (result.lyricMatches.isNotEmpty()) {
                item("lyric_hdr") { Text("KHỚP LỜI BÀI HÁT", color = accent, fontSize = 15.sp, fontWeight = FontWeight.ExtraBold) }
                items(result.lyricMatches) { m ->
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        TrackRowItem(
                            track = m.track,
                            accent = accent,
                            isCurrent = m.track.id == currentTrackId,
                            isLiked = m.track.id in likedIds,
                            onPlay = { onPlayTrack(m.track, listOf(m.track), 0) },
                            onToggleLike = { onToggleLike(m.track) },
                        )
                        Text("“${m.snippet}”", color = MuzizColors.TextSecondary, fontSize = 12.sp, modifier = Modifier.padding(start = 12.dp))
                    }
                }
            }
            if (result.songs.isNotEmpty()) {
                item("songs_hdr") { Text("BÀI HÁT", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold) }
                itemsIndexed(result.songs.take(12)) { idx, t ->
                    TrackRowItem(
                        track = t,
                        accent = accent,
                        isCurrent = t.id == currentTrackId,
                        isLiked = t.id in likedIds,
                        onPlay = { onPlayTrack(t, result.songs, idx) },
                        onToggleLike = { onToggleLike(t) },
                    )
                }
            }
            if (result.videos.isNotEmpty()) {
                item("videos_hdr") { Text("VIDEO YOUTUBE", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold) }
                itemsIndexed(result.videos.take(12)) { idx, v ->
                    TrackRowItem(
                        track = v,
                        accent = accent,
                        isCurrent = v.id == currentTrackId,
                        isLiked = v.id in likedIds,
                        onPlay = { onPlayVideo(v, result.videos, idx) },
                        onToggleLike = { onToggleLike(v) },
                    )
                }
            }
            if (result.artists.isNotEmpty()) {
                item("artists_row") {
                    Text("NGHỆ SĨ", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold)
                    Spacer(Modifier.height(8.dp))
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        items(result.artists) { c -> PosterCard(c, accent) { onOpenCard(c) } }
                    }
                }
            }
            if (result.albums.isNotEmpty()) {
                item("albums_row") {
                    Text("ALBUM", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold)
                    Spacer(Modifier.height(8.dp))
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        items(result.albums) { c -> PosterCard(c, accent) { onOpenCard(c) } }
                    }
                }
            }
        }
    }
}

@Composable
fun LibraryScreen(
    likedTracks: List<Track>,
    playlists: List<Card>,
    syncing: Boolean,
    loggedIn: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onSyncLiked: () -> Unit,
    onPlayAll: (List<Track>, Boolean) -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onToggleLike: (Track) -> Unit,
    onGoLogin: () -> Unit,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 28.dp, vertical = 22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item("lib_header") {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("THƯ VIỆN & BÀI HÁT ĐÃ THÍCH", color = Color.White, fontSize = 22.sp, fontWeight = FontWeight.ExtraBold)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (likedTracks.isNotEmpty()) {
                        ActionButton("Phát tất cả", Icons.Rounded.PlayArrow, accent, true) { onPlayAll(likedTracks, false) }
                        ActionButton("Xáo trộn", Icons.Rounded.Shuffle, accent, false) { onPlayAll(likedTracks, true) }
                    }
                    ActionButton(
                        if (syncing) "Đang đồng bộ..." else "Đồng bộ Muziz",
                        Icons.Rounded.Refresh,
                        accent,
                        false,
                        onSyncLiked,
                    )
                }
            }
        }

        if (!loggedIn) {
            item("login_card") {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(18.dp))
                        .background(MuzizColors.GlassTier2)
                        .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(18.dp))
                        .padding(18.dp),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Chưa kết nối tài khoản Muziz", color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                        Spacer(Modifier.height(4.dp))
                        Text("Đăng nhập nhanh từ điện thoại / máy Mac trong Cài đặt để đồng bộ Bài hát đã thích & Playlist.", color = MuzizColors.TextSecondary, fontSize = 13.sp)
                    }
                    Spacer(Modifier.width(16.dp))
                    ActionButton("Đăng nhập ngay", Icons.Rounded.ArrowBack, accent, true, onGoLogin)
                }
            }
        }

        if (playlists.isNotEmpty()) {
            item("lib_playlists") {
                Text("DANH SÁCH PHÁT", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold)
                Spacer(Modifier.height(8.dp))
                LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    items(playlists) { c -> PosterCard(c, accent) { onOpenCard(c) } }
                }
            }
        }

        if (likedTracks.isEmpty()) {
            item("empty") {
                Text(
                    "Chưa có bài hát đã thích. Bấm tim trên bài hát bất kỳ hoặc bấm “Đồng bộ Muziz” ở trên.",
                    color = MuzizColors.TextSecondary,
                    fontSize = 14.sp,
                    modifier = Modifier.padding(top = 18.dp),
                )
            }
        } else {
            itemsIndexed(likedTracks) { idx, t ->
                TrackRowItem(
                    track = t,
                    accent = accent,
                    isCurrent = t.id == currentTrackId,
                    isLiked = t.id in likedIds,
                    onPlay = { onPlayTrack(t, likedTracks, idx) },
                    onToggleLike = { onToggleLike(t) },
                )
            }
        }
    }
}

@Composable
fun ArtistDetailScreen(
    artist: ArtistDetailPage?,
    loading: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onBack: () -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    if (loading && artist == null) {
        LoadingCenter(accent, "Đang tải trang Nghệ sĩ...")
        return
    }
    val a = artist ?: return
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 28.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item("hdr") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                ActionButton("Quay lại", Icons.Rounded.ArrowBack, accent, false, onBack)
                AsyncImage(
                    model = a.thumb,
                    contentDescription = a.name,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier
                        .size(72.dp)
                        .clip(CircleShape)
                        .border(2.dp, accent, CircleShape),
                )
                Column {
                    Text(a.name, color = Color.White, fontSize = 26.sp, fontWeight = FontWeight.ExtraBold)
                    if (!a.subscribers.isNullOrBlank()) {
                        Text(a.subscribers, color = MuzizColors.TextSecondary, fontSize = 13.5.sp)
                    }
                }
            }
        }
        if (a.topSongs.isNotEmpty()) {
            item("top_hdr") { Text("BÀI HÁT PHỔ BIẾN", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold) }
            itemsIndexed(a.topSongs) { idx, t ->
                TrackRowItem(
                    track = t,
                    accent = accent,
                    isCurrent = t.id == currentTrackId,
                    isLiked = t.id in likedIds,
                    onPlay = { onPlayTrack(t, a.topSongs, idx) },
                    onToggleLike = { onToggleLike(t) },
                )
            }
        }
        if (a.albums.isNotEmpty()) {
            item("albums") {
                Text("ALBUM", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold)
                Spacer(Modifier.height(8.dp))
                LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    items(a.albums) { c -> PosterCard(c, accent) { onOpenCard(c) } }
                }
            }
        }
        if (a.singles.isNotEmpty()) {
            item("singles") {
                Text("ĐĨA ĐƠN", color = Color.White, fontSize = 16.sp, fontWeight = FontWeight.ExtraBold)
                Spacer(Modifier.height(8.dp))
                LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    items(a.singles) { c -> PosterCard(c, accent) { onOpenCard(c) } }
                }
            }
        }
    }
}

@Composable
fun CollectionDetailScreen(
    collection: CollectionPage?,
    loading: Boolean,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onBack: () -> Unit,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    if (loading && collection == null) {
        LoadingCenter(accent, "Đang tải danh sách phát...")
        return
    }
    val c = collection ?: return
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 28.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item("hdr") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                ActionButton("Quay lại", Icons.Rounded.ArrowBack, accent, false, onBack)
                AsyncImage(
                    model = c.thumb,
                    contentDescription = c.title,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.size(76.dp).clip(RoundedCornerShape(14.dp)),
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(c.title, color = Color.White, fontSize = 24.sp, fontWeight = FontWeight.ExtraBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (c.subtitle.isNotBlank()) {
                        Text(c.subtitle, color = MuzizColors.TextSecondary, fontSize = 13.sp, maxLines = 1)
                    }
                }
                if (c.tracks.isNotEmpty()) {
                    ActionButton("Phát tất cả", Icons.Rounded.PlayArrow, accent, true) { onPlayTrack(c.tracks.first(), c.tracks, 0) }
                }
            }
        }
        itemsIndexed(c.tracks) { idx, t ->
            TrackRowItem(
                track = t,
                accent = accent,
                isCurrent = t.id == currentTrackId,
                isLiked = t.id in likedIds,
                onPlay = { onPlayTrack(t, c.tracks, idx) },
                onToggleLike = { onToggleLike(t) },
            )
        }
    }
}

@Composable
fun SettingsScreen(
    account: AccountStatus,
    pairingUrl: String,
    accent: Color,
    mochiEnabled: Boolean,
    mochiEyeColor: MochiEyeColor,
    mochiFurSkin: MochiFurSkin,
    onToggleMochi: () -> Unit,
    onSelectMochiEye: (MochiEyeColor) -> Unit,
    onSelectMochiFur: (MochiFurSkin) -> Unit,
    onLogout: () -> Unit,
) {
    val glassTier = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}) — Full Liquid Glass GPU Blur"
    } else {
        "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}) — Frosted Glass 60fps tối ưu cho TV"
    }
    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 36.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            Text("CÀI ĐẶT MUZIZ TV", color = Color.White, fontSize = 24.sp, fontWeight = FontWeight.ExtraBold)
        }

        item {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(20.dp))
                    .background(MuzizColors.GlassTier2)
                    .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(20.dp))
                    .padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    MochiTvMascot(
                        size = 52.dp,
                        isPlaying = mochiEnabled,
                        singing = false,
                        eyeColor = mochiEyeColor,
                        furSkin = mochiFurSkin,
                        songAccent = accent,
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Linh vật Mochi", color = Color.White, fontSize = 17.sp, fontWeight = FontWeight.Bold)
                        Text(
                            "Bộ lông: ${mochiFurSkin.label}  •  Màu mắt: ${mochiEyeColor.label}",
                            color = MuzizColors.TextSecondary,
                            fontSize = 13.5.sp,
                        )
                    }
                    ActionButton(
                        label = if (mochiEnabled) "Đang bật Mochi" else "Đang tắt Mochi",
                        icon = Icons.Rounded.MusicNote,
                        accent = accent,
                        primary = mochiEnabled,
                        onClick = onToggleMochi,
                    )
                }

                if (mochiEnabled) {
                    Text("Màu lông Mochi", color = MuzizColors.TextSecondary, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        items(MochiFurSkin.entries) { skin ->
                            val selected = skin == mochiFurSkin
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .tvGlassCard(
                                        accent = accent,
                                        shape = RoundedCornerShape(999.dp),
                                        baseFill = if (selected) accent.copy(alpha = 0.28f) else MuzizColors.GlassTier1,
                                        onClick = { onSelectMochiFur(skin) },
                                    )
                                    .padding(horizontal = 14.dp, vertical = 8.dp),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(16.dp)
                                        .clip(CircleShape)
                                        .background(
                                            Brush.linearGradient(listOf(skin.primaryColor, skin.secondaryColor)),
                                        )
                                        .border(
                                            1.2.dp,
                                            if (selected || skin == MochiFurSkin.BLACK) Color.White else Color.White.copy(alpha = 0.35f),
                                            CircleShape,
                                        ),
                                )
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    text = skin.label,
                                    color = Color.White,
                                    fontSize = 13.sp,
                                    fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                                )
                            }
                        }
                    }

                    Text("Màu mắt Mochi", color = MuzizColors.TextSecondary, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold)
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        items(MochiEyeColor.entries) { ec ->
                            val selected = ec == mochiEyeColor
                            val previewColor = if (ec == MochiEyeColor.FOLLOW_SONG) accent else ec.leftIris
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .tvGlassCard(
                                        accent = accent,
                                        shape = RoundedCornerShape(999.dp),
                                        baseFill = if (selected) accent.copy(alpha = 0.28f) else MuzizColors.GlassTier1,
                                        onClick = { onSelectMochiEye(ec) },
                                    )
                                    .padding(horizontal = 14.dp, vertical = 8.dp),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(14.dp)
                                        .clip(CircleShape)
                                        .background(previewColor)
                                        .border(
                                            1.2.dp,
                                            if (ec == MochiEyeColor.BLACK || selected) Color.White else Color.Transparent,
                                            CircleShape,
                                        ),
                                )
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    text = ec.label,
                                    color = Color.White,
                                    fontSize = 13.sp,
                                    fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                                )
                            }
                        }
                    }
                }
            }
        }

        item {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(20.dp))
                    .background(MuzizColors.GlassTier2)
                    .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(20.dp))
                    .padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Tài khoản Muziz (Đăng nhập không cần gõ bằng Remote)", color = Color.White, fontSize = 17.sp, fontWeight = FontWeight.Bold)
                if (account.loggedIn) {
                    Text("Đã đăng nhập: ${account.name ?: "Tài khoản Muziz"}", color = MuzizColors.TrendUp, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold)
                    ActionButton("Đăng xuất", Icons.Rounded.ArrowBack, MuzizColors.TrendDown, false, onLogout)
                } else {
                    Text("1. Kết nối điện thoại hoặc máy Mac cùng mạng Wi-Fi với TV này.", color = MuzizColors.TextSecondary, fontSize = 14.sp)
                    Text("2. Mở trình duyệt và truy cập địa chỉ bên dưới để dán Cookie tài khoản Muziz:", color = MuzizColors.TextSecondary, fontSize = 14.sp)
                    Text(pairingUrl, color = accent, fontSize = 22.sp, fontWeight = FontWeight.ExtraBold)
                }
            }
        }

        item {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(20.dp))
                    .background(MuzizColors.GlassTier2)
                    .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(20.dp))
                    .padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("Thông tin ứng dụng", color = Color.White, fontSize = 17.sp, fontWeight = FontWeight.Bold)
                Text("Muziz TV v1.2.0 — Lõi Rust muziz-core + Mochi 13 màu mắt + Muziz Sing Karaoke + Media3 ExoPlayer", color = MuzizColors.TextSecondary, fontSize = 14.sp)
                Text("Chế độ đồ họa: $glassTier", color = accent, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun ShelfBlock(
    shelf: Shelf,
    accent: Color,
    currentTrackId: String?,
    likedIds: Set<String>,
    onPlayTrack: (Track, List<Track>, Int) -> Unit,
    onOpenCard: (Card) -> Unit,
    onToggleLike: (Track) -> Unit,
) {
    when (val kind = shelf.kind) {
        is ShelfKind.Cards -> {
            if (kind.cards.isEmpty()) return
            SectionHeader(shelf.title)
            LazyRow(
                contentPadding = PaddingValues(horizontal = 28.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                items(kind.cards) { card ->
                    PosterCard(card, accent) { onOpenCard(card) }
                }
            }
            Spacer(Modifier.height(14.dp))
        }
        is ShelfKind.Songs -> {
            if (kind.tracks.isEmpty()) return
            SectionHeader(shelf.title)
            val cols = kind.tracks.chunked(4)
            LazyRow(
                contentPadding = PaddingValues(horizontal = 28.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                itemsIndexed(cols) { ci, col ->
                    Column(
                        modifier = Modifier.width(360.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        col.forEachIndexed { ri, track ->
                            val globalIdx = ci * 4 + ri
                            TrackRowItem(
                                track = track,
                                accent = accent,
                                isCurrent = track.id == currentTrackId,
                                isLiked = track.id in likedIds,
                                onPlay = { onPlayTrack(track, kind.tracks, globalIdx) },
                                onToggleLike = { onToggleLike(track) },
                            )
                        }
                    }
                }
            }
            Spacer(Modifier.height(14.dp))
        }
    }
}

@Composable
private fun ActionButton(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    accent: Color,
    primary: Boolean,
    onClick: () -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .tvGlassCard(
                accent = accent,
                shape = RoundedCornerShape(999.dp),
                baseFill = if (primary) accent else MuzizColors.GlassTier2,
                onClick = onClick,
            )
            .padding(horizontal = 16.dp, vertical = 9.dp),
    ) {
        Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(7.dp))
        Text(label, color = Color.White, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun LoadingCenter(accent: Color, text: String) {
    Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            CircularProgressIndicator(color = accent, strokeWidth = 3.dp)
            Spacer(Modifier.height(14.dp))
            Text(text, color = MuzizColors.TextSecondary, fontSize = 15.sp)
        }
    }
}
