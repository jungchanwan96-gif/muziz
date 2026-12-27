package com.muziz.tv.ui.components

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Album
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Explore
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import com.muziz.tv.core.Card
import com.muziz.tv.core.ChartArtist
import com.muziz.tv.core.RankTrend
import com.muziz.tv.core.Track
import com.muziz.tv.player.PlaybackUiState
import com.muziz.tv.ui.theme.MuzizColors
import com.muziz.tv.ui.theme.tvGlassCard

enum class TvTab(val label: String, val icon: ImageVector) {
    HOME("Trang chủ", Icons.Rounded.Home),
    EXPLORE("Khám phá", Icons.Rounded.Explore),
    SEARCH("Tìm kiếm", Icons.Rounded.Search),
    LIBRARY("Thư viện", Icons.Rounded.LibraryMusic),
    SETTINGS("Cài đặt", Icons.Rounded.Settings),
}

@Composable
fun TvNavigationRail(
    selectedTab: TvTab,
    accent: Color,
    isPlaying: Boolean,
    mochiEnabled: Boolean = true,
    mochiEyeColor: MochiEyeColor = MochiEyeColor.GOLD,
    mochiFurSkin: MochiFurSkin = MochiFurSkin.BLACK,
    trackTitle: String = "",
    artistText: String = "",
    onSelect: (TvTab) -> Unit,
    onOpenNowPlaying: () -> Unit,
) {
    Column(
        modifier = Modifier
            .width(196.dp)
            .fillMaxHeight()
            .background(MuzizColors.GlassTier1)
            .border(1.dp, MuzizColors.SpecularRim)
            .padding(horizontal = 16.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
            ) {
                if (mochiEnabled) {
                    MochiTvMascot(
                        size = 38.dp,
                        isPlaying = isPlaying,
                        singing = false,
                        searching = selectedTab == TvTab.SEARCH,
                        eyeColor = mochiEyeColor,
                        furSkin = mochiFurSkin,
                        songAccent = accent,
                        trackTitle = trackTitle,
                        artistText = artistText,
                    )
                    Spacer(Modifier.width(10.dp))
                }
                Column {
                    Text(
                        text = "MUZIZ",
                        color = MuzizColors.TextPrimary,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.ExtraBold,
                        letterSpacing = 1.6.sp,
                    )
                    Text(
                        text = "ANDROID TV",
                        color = accent,
                        fontSize = 10.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = 1.2.sp,
                    )
                }
            }
            Spacer(Modifier.height(14.dp))
            TvTab.entries.forEach { tab ->
                val active = tab == selectedTab
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .tvGlassCard(
                            accent = accent,
                            shape = RoundedCornerShape(14.dp),
                            baseFill = if (active) accent.copy(alpha = 0.28f) else Color.Transparent,
                            focusScale = 1.03f,
                            borderWidth = if (active) 1.dp else 0.dp,
                            onClick = { onSelect(tab) },
                        )
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                ) {
                    Icon(
                        imageVector = tab.icon,
                        contentDescription = tab.label,
                        tint = if (active) Color.White else MuzizColors.TextSecondary,
                        modifier = Modifier.size(20.dp),
                    )
                    Spacer(Modifier.width(12.dp))
                    Text(
                        text = tab.label,
                        color = if (active) Color.White else MuzizColors.TextSecondary,
                        fontSize = 14.sp,
                        fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                        maxLines = 1,
                    )
                }
            }
        }

        // Quick jump to Fullscreen Now Playing / Karaoke
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .tvGlassCard(
                    accent = accent,
                    shape = RoundedCornerShape(14.dp),
                    baseFill = accent.copy(alpha = 0.16f),
                    onClick = onOpenNowPlaying,
                )
                .padding(horizontal = 12.dp, vertical = 11.dp),
        ) {
            Icon(Icons.Rounded.Album, contentDescription = null, tint = accent, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(10.dp))
            Text(
                text = "Đang phát",
                color = MuzizColors.TextPrimary,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
fun SectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 28.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = title.uppercase(),
            color = MuzizColors.TextPrimary,
            fontSize = 19.sp,
            fontWeight = FontWeight.ExtraBold,
            letterSpacing = 1.1.sp,
        )
        trailing?.invoke()
    }
}

@Composable
fun PosterCard(
    card: Card,
    accent: Color,
    onClick: () -> Unit,
) {
    val cardWidth = if (card.wide) 264.dp else 172.dp
    val imgHeight = if (card.wide) 148.dp else 172.dp
    Column(
        modifier = Modifier
            .width(cardWidth)
            .tvGlassCard(accent = accent, shape = RoundedCornerShape(18.dp), onClick = onClick)
            .padding(10.dp),
    ) {
        AsyncImage(
            model = card.thumb,
            contentDescription = card.title,
            contentScale = ContentScale.Crop,
            modifier = Modifier
                .fillMaxWidth()
                .height(imgHeight)
                .clip(if (card.round) CircleShape else RoundedCornerShape(12.dp))
                .background(Color(0x22FFFFFF)),
        )
        Spacer(Modifier.height(10.dp))
        Text(
            text = card.title,
            color = MuzizColors.TextPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (card.subtitle.isNotBlank()) {
            Spacer(Modifier.height(2.dp))
            Text(
                text = card.subtitle,
                color = MuzizColors.TextSecondary,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun TrackRowItem(
    track: Track,
    accent: Color,
    isCurrent: Boolean,
    isLiked: Boolean,
    onPlay: () -> Unit,
    onToggleLike: (() -> Unit)? = null,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .tvGlassCard(
                accent = accent,
                shape = RoundedCornerShape(14.dp),
                baseFill = if (isCurrent) accent.copy(alpha = 0.22f) else MuzizColors.GlassTier2,
                focusScale = 1.02f,
                onClick = onPlay,
            )
            .padding(horizontal = 12.dp, vertical = 9.dp),
    ) {
        AsyncImage(
            model = track.thumb,
            contentDescription = track.title,
            contentScale = ContentScale.Crop,
            modifier = Modifier
                .size(50.dp)
                .clip(RoundedCornerShape(10.dp))
                .background(Color(0x22FFFFFF)),
        )
        Spacer(Modifier.width(14.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = track.title,
                color = if (isCurrent) accent else MuzizColors.TextPrimary,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(2.dp))
            val sub = listOfNotNull(
                track.artistText.takeIf { it.isNotBlank() },
                track.playsText?.takeIf { it.isNotBlank() },
            ).joinToString(" • ")
            Text(
                text = sub,
                color = MuzizColors.TextSecondary,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (track.durationText.isNotBlank()) {
            Text(
                text = track.durationText,
                color = MuzizColors.TextMeta,
                fontSize = 12.sp,
                modifier = Modifier.padding(end = 10.dp),
            )
        }
        if (onToggleLike != null) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .size(34.dp)
                    .tvGlassCard(
                        accent = MuzizColors.HeartCrimson,
                        shape = CircleShape,
                        baseFill = Color.Transparent,
                        borderWidth = 0.dp,
                        onClick = onToggleLike,
                    ),
            ) {
                Icon(
                    imageVector = if (isLiked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
                    contentDescription = "Thích",
                    tint = if (isLiked) MuzizColors.HeartCrimson else MuzizColors.TextSecondary,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

/**
 * 4-row column horizontal grid for "Nghệ sĩ hàng đầu" matching Muziz macOS v1.3.7:
 * Circular avatar + ▲/▼/• rank trend + rank number + Artist name + subscriber count.
 */
@Composable
fun TopArtistsShelf(
    title: String,
    artists: List<ChartArtist>,
    accent: Color,
    onOpenArtist: (String) -> Unit,
) {
    if (artists.isEmpty()) return
    Column {
        SectionHeader(title = title)
        val columns = artists.chunked(4)
        LazyRow(
            contentPadding = PaddingValues(horizontal = 28.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            items(columns) { col ->
                Column(
                    modifier = Modifier.width(340.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    col.forEach { artist ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .tvGlassCard(
                                    accent = accent,
                                    shape = RoundedCornerShape(14.dp),
                                    focusScale = 1.03f,
                                    onClick = { onOpenArtist(artist.id) },
                                )
                                .padding(horizontal = 12.dp, vertical = 9.dp),
                        ) {
                            AsyncImage(
                                model = artist.thumb,
                                contentDescription = artist.name,
                                contentScale = ContentScale.Crop,
                                modifier = Modifier
                                    .size(46.dp)
                                    .clip(CircleShape)
                                    .border(1.dp, Color(0x33FFFFFF), CircleShape)
                                    .background(Color(0x22FFFFFF)),
                            )
                            Spacer(Modifier.width(12.dp))
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.width(42.dp),
                            ) {
                                TrendGlyph(artist.trend)
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    text = artist.rank.toString(),
                                    color = if (artist.rank <= 3) Color.White else MuzizColors.TextSecondary,
                                    fontSize = 13.5.sp,
                                    fontWeight = if (artist.rank <= 3) FontWeight.Bold else FontWeight.Medium,
                                )
                            }
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = artist.name,
                                    color = MuzizColors.TextPrimary,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (artist.subtitle.isNotBlank()) {
                                    Text(
                                        text = artist.subtitle,
                                        color = MuzizColors.TextSecondary,
                                        fontSize = 11.5.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                            Icon(
                                imageVector = Icons.Rounded.ChevronRight,
                                contentDescription = null,
                                tint = MuzizColors.TextMeta,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(14.dp))
    }
}

@Composable
private fun TrendGlyph(trend: RankTrend) {
    Canvas(modifier = Modifier.size(10.dp)) {
        val w = size.width
        val h = size.height
        when (trend) {
            RankTrend.UP -> {
                val p = Path().apply {
                    moveTo(w * 0.5f, h * 0.15f)
                    lineTo(w * 0.92f, h * 0.85f)
                    lineTo(w * 0.08f, h * 0.85f)
                    close()
                }
                drawPath(p, MuzizColors.TrendUp)
            }
            RankTrend.DOWN -> {
                val p = Path().apply {
                    moveTo(w * 0.5f, h * 0.85f)
                    lineTo(w * 0.92f, h * 0.15f)
                    lineTo(w * 0.08f, h * 0.15f)
                    close()
                }
                drawPath(p, MuzizColors.TrendDown)
            }
            RankTrend.NEUTRAL -> {
                drawCircle(MuzizColors.TextMeta, radius = 2.6.dp.toPx(), center = Offset(w * 0.5f, h * 0.5f))
            }
        }
    }
}

@Composable
fun MiniNowPlayingBar(
    playback: PlaybackUiState,
    mochiEnabled: Boolean = true,
    mochiEyeColor: MochiEyeColor = MochiEyeColor.GOLD,
    mochiFurSkin: MochiFurSkin = MochiFurSkin.BLACK,
    onOpenFullscreen: () -> Unit,
    onTogglePlay: () -> Unit,
) {
    val track = playback.currentTrack ?: return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 12.dp)
            .tvGlassCard(
                accent = playback.accentColor,
                shape = RoundedCornerShape(22.dp),
                baseFill = MuzizColors.GlassTier3,
                focusScale = 1.015f,
                onClick = onOpenFullscreen,
            )
            .padding(horizontal = 16.dp, vertical = 10.dp),
    ) {
        AsyncImage(
            model = track.thumb,
            contentDescription = track.title,
            contentScale = ContentScale.Crop,
            modifier = Modifier
                .size(46.dp)
                .clip(CircleShape)
                .border(1.5.dp, playback.accentColor.copy(alpha = 0.7f), CircleShape),
        )
        Spacer(Modifier.width(14.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = track.title,
                color = MuzizColors.TextPrimary,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = track.artistText,
                color = MuzizColors.TextSecondary,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (mochiEnabled) {
            MochiTvMascot(
                size = 38.dp,
                isPlaying = playback.isPlaying,
                singing = playback.lyrics?.synced == true,
                eyeColor = mochiEyeColor,
                furSkin = mochiFurSkin,
                songAccent = playback.accentColor,
                trackTitle = track.title,
                artistText = track.artistText,
            )
            Spacer(Modifier.width(12.dp))
        }
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(40.dp)
                .tvGlassCard(
                    accent = playback.accentColor,
                    shape = CircleShape,
                    baseFill = playback.accentColor,
                    onClick = onTogglePlay,
                ),
        ) {
            Icon(
                imageVector = if (playback.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                contentDescription = "Phát / Tạm dừng",
                tint = Color.White,
                modifier = Modifier.size(22.dp),
            )
        }
    }
}

/**
 * 13 customizable eye color presets synced with macOS Muziz v1.5.21 (12 static + FollowSong).
 */
enum class MochiEyeColor(
    val key: String,
    val label: String,
    val leftIris: Color,
    val rightIris: Color,
) {
    GOLD("gold", "Vàng mật ong", Color(0xFFFFD046), Color(0xFFFFD046)),
    WHITE("white", "Trắng tinh", Color(0xFFFFFFFF), Color(0xFFFFFFFF)),
    EMERALD("emerald", "Xanh ngọc", Color(0xFF4DE8A8), Color(0xFF4DE8A8)),
    SAPPHIRE("sapphire", "Xanh biển", Color(0xFF5CC8FF), Color(0xFF5CC8FF)),
    LAVENDER("lavender", "Hồng tím", Color(0xFFE598FF), Color(0xFFE598FF)),
    BLACK("black", "Đen tuyền", Color(0xFF0A0B14), Color(0xFF0A0B14)),
    ODD_EYE("odd_eye", "Xanh / Vàng", Color(0xFF5CC8FF), Color(0xFFFFD046)),
    RUBY("ruby", "Đỏ hồng ngọc", Color(0xFFFF4D6D), Color(0xFFFF4D6D)),
    AMBER("amber", "Cam hổ phách", Color(0xFFFF9436), Color(0xFFFF9436)),
    ROSE("rose", "Hồng đào", Color(0xFFFF8AC8), Color(0xFFFF8AC8)),
    CYAN("cyan", "Xanh băng", Color(0xFF4CF2FF), Color(0xFF4CF2FF)),
    SILVER("silver", "Bạc ánh trăng", Color(0xFFD8DFEC), Color(0xFFD8DFEC)),
    ODD_PINK_CYAN("odd_pink_cyan", "Hồng / Xanh băng", Color(0xFFFF7EC6), Color(0xFF4CF2FF)),
    ODD_EMERALD_AMBER("odd_emerald_amber", "Lục bảo / Cam", Color(0xFF4DE8A8), Color(0xFFFF9838)),
    FOLLOW_SONG("follow_song", "Theo bài hát", Color(0xFFFFD046), Color(0xFFFFD046));

    companion object {
        fun fromKey(k: String): MochiEyeColor = entries.firstOrNull { it.key == k } ?: GOLD
    }
}

/** 7 cat-coat fur skins synced with macOS Muziz (`FurSkin`). */
enum class MochiFurSkin(
    val key: String,
    val label: String,
    val primaryColor: Color,
    val secondaryColor: Color,
    val accentColor: Color,
    val darkFace: Boolean,
) {
    BLACK("black", "Mochi đen", Color(0xFF0B0C16), Color(0xFF14182B), Color(0xFFC49BFF), true),
    TUXEDO("tuxedo", "Tuxedo", Color(0xFF101320), Color(0xFFF5F7FC), Color(0xFFF5F7FC), true),
    ORANGE_TABBY("orange_tabby", "Mướp vàng", Color(0xFFF89B2E), Color(0xFFB5470E), Color(0xFFFFF3E2), false),
    SILVER_TABBY("silver_tabby", "Mướp xám", Color(0xFF9AA2B0), Color(0xFF363C4A), Color(0xFFF2F5FA), false),
    SIAMESE("siamese", "Mèo Xiêm", Color(0xFFF0E0C4), Color(0xFF4A3327), Color(0xFF4A3327), true),
    CALICO("calico", "Tam thể", Color(0xFFFAF6F0), Color(0xFFEE8422), Color(0xFF3E2A22), false),
    GREY_WHITE("grey_white", "Xám trắng", Color(0xFF969EAB), Color(0xFFF5F7FC), Color(0xFFF5F7FC), false);

    companion object {
        fun fromKey(k: String): MochiFurSkin = entries.firstOrNull { it.key == k } ?: BLACK
    }
}

private enum class MochiTvContext {
    IDLE, CONFUSED, RAIN, SAD, DJ, GUITAR, PIANO, DRUMS, TRUMPET, KARAOKE, CHILL
}

private fun resolveMochiTvContext(
    title: String,
    artist: String,
    isPlaying: Boolean,
    singing: Boolean,
    searching: Boolean,
): MochiTvContext {
    if (searching) return MochiTvContext.CONFUSED
    if (!isPlaying) return MochiTvContext.IDLE
    val meta = "${title.lowercase()} ${artist.lowercase()}"
    if (listOf("mưa", "rain", "drizzle", "umbrella", "storm").any { meta.contains(it) }) return MochiTvContext.RAIN
    if (listOf("trumpet", "sax", "jazz", "brass", "kèn", "swing", "bossa", "chet baker").any { meta.contains(it) }) return MochiTvContext.TRUMPET
    if (listOf("dj ", " dj", "remix", "vinahouse", "edm", "club", "nonstop", "mashup", "house", "techno").any { meta.contains(it) }) return MochiTvContext.DJ
    if (listOf("guitar", "rock", "metal", "punk", "acoustic", "indie", "ngọt", "chillies", "queen").any { meta.contains(it) }) return MochiTvContext.GUITAR
    if (listOf("drum", "trống", "rap", "hip-hop", "hip hop", "trap", "phonk", "đen", "binz", "mck", "tlinh").any { meta.contains(it) }) return MochiTvContext.DRUMS
    if (listOf("piano", "ballad", "lofi", "lo-fi", "classical", "yiruma", "instrumental", "dương cầm").any { meta.contains(it) }) return MochiTvContext.PIANO
    if (listOf("buồn", "cô đơn", "chia tay", "khóc", "sad", "heartbreak", "lonely").any { meta.contains(it) }) return MochiTvContext.SAD
    if (singing) return MochiTvContext.KARAOKE
    return MochiTvContext.CHILL
}

/**
 * Animated Mochi mascot rendered natively in Compose Canvas for 60fps Android TV rendering,
 * synced with macOS Muziz v1.5.21: 13 eye colors (including Black & FollowSong), club-tipped
 * tail, tapered white whiskers, and context-aware musical props (DJ, Guitar, Piano, Drums,
 * Trumpet, Rain Umbrella, Sad Tears, Confused Search, Karaoke).
 */
@Composable
fun MochiTvMascot(
    size: Dp,
    isPlaying: Boolean,
    singing: Boolean,
    modifier: Modifier = Modifier,
    searching: Boolean = false,
    eyeColor: MochiEyeColor = MochiEyeColor.GOLD,
    furSkin: MochiFurSkin = MochiFurSkin.BLACK,
    songAccent: Color = Color(0xFFFFD046),
    trackTitle: String = "",
    artistText: String = "",
) {
    val ctx = resolveMochiTvContext(trackTitle, artistText, isPlaying, singing, searching)
    val inf = rememberInfiniteTransition(label = "mochi")
    val bounce by inf.animateFloat(
        initialValue = 0f,
        targetValue = if (isPlaying) 1f else 0.22f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = if (ctx == MochiTvContext.DJ || ctx == MochiTvContext.DRUMS) 380 else 640, easing = LinearEasing),
            repeatMode = RepeatMode.Reverse,
        ),
        label = "mochiBounce",
    )
    val blinkPhase by inf.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 3600, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "mochiBlink",
    )
    val blinkClosed = blinkPhase in 0.94f..0.985f

    val irisL = if (eyeColor == MochiEyeColor.FOLLOW_SONG) songAccent else eyeColor.leftIris
    val irisR = if (eyeColor == MochiEyeColor.FOLLOW_SONG) songAccent else eyeColor.rightIris
    val isBlackEye = eyeColor == MochiEyeColor.BLACK
    val isLightFur = furSkin != MochiFurSkin.BLACK && furSkin != MochiFurSkin.TUXEDO
    val faceInk = if (furSkin.darkFace) Color.White else Color(0xFF261D1A)

    Canvas(modifier = modifier.size(size)) {
        val w = this.size.width
        val h = this.size.height
        val dy = if (ctx == MochiTvContext.CONFUSED) h * 0.06f else -bounce * h * 0.07f
        val wag = (bounce - 0.5f) * w * 0.10f

        // 1. Curved club-tipped plush tail behind right hip (breed-colored)
        val tailPath = Path().apply {
            moveTo(w * 0.74f, h * 0.74f + dy)
            cubicTo(
                w * 0.92f, h * 0.76f + dy,
                w * 0.96f + wag * 0.5f, h * 0.56f + dy,
                w * 0.87f + wag, h * 0.44f + dy,
            )
        }
        val tailFill = when (furSkin) {
            MochiFurSkin.SIAMESE -> Color(0xFF4A3327)
            MochiFurSkin.CALICO -> Color(0xFFEE8422)
            else -> furSkin.primaryColor
        }
        val tailRim = if (isLightFur) Color(0xCC231B24) else Color(0x88C49BFF)
        drawPath(tailPath, tailFill, style = androidx.compose.ui.graphics.drawscope.Stroke(width = w * 0.11f, cap = androidx.compose.ui.graphics.StrokeCap.Round))
        if (furSkin == MochiFurSkin.ORANGE_TABBY || furSkin == MochiFurSkin.SILVER_TABBY) {
            drawCircle(furSkin.secondaryColor, radius = w * 0.048f, center = Offset(w * 0.88f + wag * 0.75f, h * 0.50f + dy))
            drawCircle(furSkin.secondaryColor, radius = w * 0.045f, center = Offset(w * 0.91f + wag * 0.4f, h * 0.63f + dy))
        } else if (furSkin == MochiFurSkin.CALICO) {
            drawCircle(Color(0xFF3E2A22), radius = w * 0.052f, center = Offset(w * 0.87f + wag, h * 0.44f + dy))
        }
        drawPath(tailPath, tailRim, style = androidx.compose.ui.graphics.drawscope.Stroke(width = w * 0.025f, cap = androidx.compose.ui.graphics.StrokeCap.Round))

        // 2. Tapered pure-white whiskers behind the body (left & right)
        val wStroke = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.022f).coerceAtLeast(1f), cap = androidx.compose.ui.graphics.StrokeCap.Round)
        for (i in -1..1) {
            val wy = h * (0.56f + i * 0.055f) + dy
            drawLine(Color(0xCCFFFFFF), Offset(w * 0.19f, wy), Offset(w * 0.04f, wy + i * h * 0.025f), strokeWidth = wStroke.width)
            drawLine(Color(0xCCFFFFFF), Offset(w * 0.81f, wy), Offset(w * 0.96f, wy + i * h * 0.025f), strokeWidth = wStroke.width)
        }

        // 3. Cute articulated ears (breed-colored) + halo + plump body
        val leftEar = Path().apply {
            moveTo(w * 0.23f, h * 0.40f + dy)
            lineTo(w * 0.19f, h * 0.18f + dy)
            lineTo(w * 0.40f, h * 0.29f + dy)
            close()
        }
        val rightEar = Path().apply {
            moveTo(w * 0.77f, h * 0.40f + dy)
            lineTo(w * 0.81f, h * 0.18f + dy)
            lineTo(w * 0.60f, h * 0.29f + dy)
            close()
        }
        val leftEarCol = when (furSkin) {
            MochiFurSkin.SIAMESE -> Color(0xFF4A3327)
            MochiFurSkin.CALICO -> Color(0xFFEE8422)
            else -> furSkin.primaryColor
        }
        val rightEarCol = when (furSkin) {
            MochiFurSkin.SIAMESE -> Color(0xFF4A3327)
            MochiFurSkin.CALICO -> Color(0xFF3E2A22)
            else -> furSkin.primaryColor
        }
        val earStrokeCol = if (isLightFur) Color(0xCC231B24) else Color(0xAAFFB7E4)
        drawPath(leftEar, leftEarCol)
        drawPath(rightEar, rightEarCol)
        drawPath(leftEar, earStrokeCol, style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.024f).coerceAtLeast(1f)))
        drawPath(rightEar, earStrokeCol, style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.024f).coerceAtLeast(1f)))

        // Neon brand aura rim + breed-colored round body
        val bodyH = if (ctx == MochiTvContext.CONFUSED) h * 0.46f else h * 0.56f
        val innerH = if (ctx == MochiTvContext.CONFUSED) h * 0.40f else h * 0.50f
        drawOval(
            brush = Brush.linearGradient(listOf(MuzizColors.BrandCyan, MuzizColors.BrandViolet, Color(0xFFEC4899))),
            topLeft = Offset(w * 0.14f, h * 0.27f + dy),
            size = androidx.compose.ui.geometry.Size(w * 0.72f, bodyH),
        )
        drawOval(
            color = furSkin.primaryColor,
            topLeft = Offset(w * 0.17f, h * 0.30f + dy),
            size = androidx.compose.ui.geometry.Size(w * 0.66f, innerH),
        )

        // 3b. Breed-specific coat markings cleanly inside body oval
        when (furSkin) {
            MochiFurSkin.TUXEDO -> {
                drawOval(
                    color = Color(0xFFF5F7FC),
                    topLeft = Offset(w * 0.33f, h * 0.60f + dy),
                    size = androidx.compose.ui.geometry.Size(w * 0.34f, innerH * 0.38f),
                )
            }
            MochiFurSkin.ORANGE_TABBY, MochiFurSkin.SILVER_TABBY -> {
                val stW = (w * 0.032f).coerceAtLeast(1.3f)
                // Forehead `M` stripes
                for (dx in listOf(-0.055f, 0f, 0.055f)) {
                    drawLine(
                        furSkin.secondaryColor,
                        Offset(w * (0.50f + dx), h * 0.33f + dy),
                        Offset(w * (0.50f + dx * 0.85f), h * 0.42f + dy),
                        strokeWidth = stW,
                        cap = androidx.compose.ui.graphics.StrokeCap.Round,
                    )
                }
                // Flank stripes left & right
                for (ry in listOf(0.58f, 0.66f)) {
                    drawLine(furSkin.secondaryColor, Offset(w * 0.20f, h * ry + dy), Offset(w * 0.31f, h * ry + dy), strokeWidth = stW, cap = androidx.compose.ui.graphics.StrokeCap.Round)
                    drawLine(furSkin.secondaryColor, Offset(w * 0.80f, h * ry + dy), Offset(w * 0.69f, h * ry + dy), strokeWidth = stW, cap = androidx.compose.ui.graphics.StrokeCap.Round)
                }
            }
            MochiFurSkin.SIAMESE -> {
                // Iconic Siamese chocolate-brown face mask around eyes & nose
                drawOval(
                    color = Color(0xE84A3327),
                    topLeft = Offset(w * 0.24f, h * 0.41f + dy),
                    size = androidx.compose.ui.geometry.Size(w * 0.52f, innerH * 0.52f),
                )
            }
            MochiFurSkin.CALICO -> {
                drawCircle(Color(0xFFEE8422), radius = w * 0.11f, center = Offset(w * 0.28f, h * 0.65f + dy))
                drawCircle(Color(0xFF3E2A22), radius = w * 0.11f, center = Offset(w * 0.72f, h * 0.62f + dy))
            }
            MochiFurSkin.GREY_WHITE -> {
                drawOval(
                    color = Color(0xFFF5F7FC),
                    topLeft = Offset(w * 0.28f, h * 0.56f + dy),
                    size = androidx.compose.ui.geometry.Size(w * 0.44f, innerH * 0.46f),
                )
            }
            MochiFurSkin.BLACK -> {}
        }
        if (isLightFur) {
            drawOval(
                color = Color(0xDD231B24),
                topLeft = Offset(w * 0.17f, h * 0.30f + dy),
                size = androidx.compose.ui.geometry.Size(w * 0.66f, innerH),
                style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.026f).coerceAtLeast(1.1f)),
            )
        }

        // 4. Big expressive Mochi eyes (13 colors including crisp white-rimmed Black & FollowSong!)
        val eyeY = h * 0.53f + dy
        val eyeR = w * 0.095f
        if (blinkClosed) {
            val lidCol = if (!furSkin.darkFace) Color(0xFF261D1A) else if (isBlackEye) Color(0xFFE8EEFF) else irisL
            drawLine(lidCol, Offset(w * 0.30f, eyeY), Offset(w * 0.43f, eyeY), strokeWidth = (w * 0.045f).coerceAtLeast(1.5f))
            drawLine(lidCol, Offset(w * 0.57f, eyeY), Offset(w * 0.70f, eyeY), strokeWidth = (w * 0.045f).coerceAtLeast(1.5f))
        } else {
            for ((ex, iris) in listOf(w * 0.365f to irisL, w * 0.635f to irisR)) {
                drawCircle(iris, radius = eyeR, center = Offset(ex, eyeY))
                if (isBlackEye && furSkin.darkFace) {
                    drawCircle(Color.White, radius = eyeR, center = Offset(ex, eyeY), style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.028f).coerceAtLeast(1.2f)))
                } else if (!furSkin.darkFace) {
                    drawCircle(Color(0xDD261D1A), radius = eyeR, center = Offset(ex, eyeY), style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.022f).coerceAtLeast(1.0f)))
                }
                drawCircle(Color(0xFF050611), radius = eyeR * 0.64f, center = Offset(ex, eyeY))
                drawCircle(Color.White, radius = eyeR * 0.24f, center = Offset(ex - eyeR * 0.24f, eyeY - eyeR * 0.24f))
            }
        }

        // Subtle rosy cheek blush + cute mouth (adaptive ink on light/dark fur)
        drawCircle(Color(0x55F396D8), radius = w * 0.052f, center = Offset(w * 0.25f, h * 0.61f + dy))
        drawCircle(Color(0x55F396D8), radius = w * 0.052f, center = Offset(w * 0.75f, h * 0.61f + dy))
        if (ctx == MochiTvContext.KARAOKE) {
            drawCircle(Color(0xFFF396D8), radius = w * (0.048f + 0.015f * bounce), center = Offset(w * 0.50f, h * 0.64f + dy))
        } else {
            drawCircle(faceInk, radius = (w * 0.024f).coerceAtLeast(1f), center = Offset(w * 0.50f, h * 0.61f + dy))
        }

        // 5. Context-aware signature prop overlay (DJ, Guitar, Piano, Drums, Trumpet, Umbrella, Sad Tears, Confused)
        when (ctx) {
            MochiTvContext.RAIN -> {
                val dome = Path().apply {
                    moveTo(w * 0.10f, h * 0.28f + dy)
                    cubicTo(w * 0.26f, h * 0.04f + dy, w * 0.74f, h * 0.04f + dy, w * 0.90f, h * 0.28f + dy)
                    close()
                }
                drawPath(dome, Color(0xE0F4F8FF))
                drawLine(Color(0xFF9AD8FF), Offset(w * 0.14f, h * 0.36f), Offset(w * 0.10f, h * 0.48f), strokeWidth = (w * 0.025f).coerceAtLeast(1f))
                drawLine(Color(0xFF9AD8FF), Offset(w * 0.88f, h * 0.34f), Offset(w * 0.84f, h * 0.46f), strokeWidth = (w * 0.025f).coerceAtLeast(1f))
            }
            MochiTvContext.DJ -> {
                drawRoundRect(Color(0xFFF2F4FF), Offset(w * 0.14f, h * 0.72f), androidx.compose.ui.geometry.Size(w * 0.72f, h * 0.20f), androidx.compose.ui.geometry.CornerRadius(w * 0.06f))
                drawOval(Color(0xFF0A0B14), Offset(w * 0.22f, h * 0.74f), androidx.compose.ui.geometry.Size(w * 0.42f, h * 0.16f))
                drawCircle(Color.White, radius = w * 0.032f, center = Offset(w * 0.43f, h * 0.82f))
            }
            MochiTvContext.GUITAR -> {
                drawLine(Color.White, Offset(w * 0.28f, h * 0.78f + dy), Offset(w * 0.88f, h * 0.44f + dy), strokeWidth = (w * 0.075f).coerceAtLeast(2.5f), cap = androidx.compose.ui.graphics.StrokeCap.Round)
                drawCircle(Color(0xFF10121E), radius = w * 0.13f, center = Offset(w * 0.32f, h * 0.76f + dy))
                drawCircle(Color.White, radius = w * 0.07f, center = Offset(w * 0.34f, h * 0.75f + dy))
            }
            MochiTvContext.PIANO -> {
                drawRoundRect(Color(0xFFD42E2E), Offset(w * 0.14f, h * 0.72f), androidx.compose.ui.geometry.Size(w * 0.72f, h * 0.22f), androidx.compose.ui.geometry.CornerRadius(w * 0.04f))
                drawRect(Color.White, Offset(w * 0.19f, h * 0.74f), androidx.compose.ui.geometry.Size(w * 0.62f, h * 0.12f))
                for (k in 0..4) {
                    drawRect(Color(0xFF282A34), Offset(w * (0.24f + k * 0.11f), h * 0.74f), androidx.compose.ui.geometry.Size(w * 0.055f, h * 0.07f))
                }
            }
            MochiTvContext.DRUMS -> {
                drawCircle(Color.White, radius = w * 0.14f, center = Offset(w * 0.72f, h * 0.80f))
                drawCircle(Color(0xFF141620), radius = w * 0.14f, center = Offset(w * 0.72f, h * 0.80f), style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.03f).coerceAtLeast(1.2f)))
                drawOval(Color.White, Offset(w * 0.14f, h * 0.72f), androidx.compose.ui.geometry.Size(w * 0.30f, h * 0.14f))
            }
            MochiTvContext.TRUMPET -> {
                drawLine(Color(0xFFF0F4FF), Offset(w * 0.44f, h * 0.64f + dy), Offset(w * 0.86f, h * 0.74f + dy), strokeWidth = (w * 0.065f).coerceAtLeast(2.2f))
                drawOval(Color(0xFFF0F4FF), Offset(w * 0.80f, h * 0.62f + dy), androidx.compose.ui.geometry.Size(w * 0.16f, h * 0.24f))
                drawCircle(Color(0xFF0A0B14), radius = w * 0.045f, center = Offset(w * 0.88f, h * 0.74f + dy))
            }
            MochiTvContext.SAD -> {
                drawCircle(Color(0xCC56D4FF), radius = w * 0.045f, center = Offset(w * 0.34f, eyeY + eyeR * 0.95f))
                drawCircle(Color(0xCC56D4FF), radius = w * 0.045f, center = Offset(w * 0.66f, eyeY + eyeR * 0.95f))
            }
            MochiTvContext.CONFUSED -> {
                drawCircle(Color.White, radius = w * 0.13f, center = Offset(w * 0.72f, h * 0.18f))
                drawCircle(Color(0xFF141620), radius = w * 0.07f, center = Offset(w * 0.72f, h * 0.18f), style = androidx.compose.ui.graphics.drawscope.Stroke(width = (w * 0.025f).coerceAtLeast(1f)))
            }
            else -> {}
        }
    }
}
