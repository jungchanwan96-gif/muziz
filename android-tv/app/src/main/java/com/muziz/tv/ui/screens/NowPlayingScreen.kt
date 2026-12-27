package com.muziz.tv.ui.screens

import android.view.ViewGroup
import androidx.annotation.OptIn
import androidx.compose.animation.core.LinearEasing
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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Bedtime
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.OndemandVideo
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import coil.compose.AsyncImage
import com.muziz.tv.core.LyricsResult
import com.muziz.tv.player.PlaybackUiState
import com.muziz.tv.player.PlayerMode
import com.muziz.tv.ui.components.MochiEyeColor
import com.muziz.tv.ui.components.MochiFurSkin
import com.muziz.tv.ui.components.MochiTvMascot
import com.muziz.tv.ui.theme.AdaptiveLiquidGlassBackdrop
import com.muziz.tv.ui.theme.MuzizColors
import com.muziz.tv.ui.theme.tvGlassCard

@OptIn(UnstableApi::class)
@Composable
fun NowPlayingScreen(
    playback: PlaybackUiState,
    exoPlayer: ExoPlayer,
    isLiked: Boolean,
    mochiEnabled: Boolean = true,
    mochiEyeColor: MochiEyeColor = MochiEyeColor.GOLD,
    mochiFurSkin: MochiFurSkin = MochiFurSkin.BLACK,
    onBack: () -> Unit,
    onTogglePlay: () -> Unit,
    onNext: () -> Unit,
    onPrevious: () -> Unit,
    onSeekBy: (Long) -> Unit,
    onSetMode: (PlayerMode) -> Unit,
    onCycleSing: () -> Unit,
    onToggleLike: () -> Unit,
) {
    val track = playback.currentTrack
    val chill = playback.mode == PlayerMode.CHILL_NIGHT

    AdaptiveLiquidGlassBackdrop(
        posterUrl = track?.thumb,
        accent = playback.accentColor,
        secondaryAccent = playback.secondaryAccent,
        dimmed = chill,
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .onPreviewKeyEvent { ev ->
                    if (ev.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    when (ev.key) {
                        Key.MediaPlayPause, Key.MediaPlay, Key.MediaPause -> {
                            onTogglePlay(); true
                        }
                        Key.MediaNext -> { onNext(); true }
                        Key.MediaPrevious -> { onPrevious(); true }
                        Key.MediaFastForward -> { onSeekBy(10_000L); true }
                        Key.MediaRewind -> { onSeekBy(-10_000L); true }
                        else -> false
                    }
                },
        ) {
            if (playback.mode == PlayerMode.VIDEO_MV) {
                // Hardware-accelerated 4K/1080p60 ExoPlayer video surface
                AndroidView(
                    factory = { ctx ->
                        PlayerView(ctx).apply {
                            player = exoPlayer
                            useController = false
                            resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                            layoutParams = ViewGroup.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT,
                                ViewGroup.LayoutParams.MATCH_PARENT,
                            )
                        }
                    },
                    update = { it.player = exoPlayer },
                    modifier = Modifier.fillMaxSize(),
                )
                // Soft dark scrim at bottom for readable Glass controls & optional karaoke line
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(210.dp)
                        .align(Alignment.BottomCenter)
                        .background(Color(0xB307070C)),
                )
            }

            if (chill) {
                // Chill Night: pure serene Vinyl Turntable + Poster + Mochi centered
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        TurntableVisual(
                            posterUrl = track?.thumb,
                            isPlaying = playback.isPlaying,
                            accent = playback.accentColor,
                            sizeScale = 1.18f,
                        )
                        Spacer(Modifier.height(28.dp))
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ModePill(
                                label = "Thoát Chill Night",
                                icon = Icons.Rounded.Bedtime,
                                active = true,
                                accent = playback.accentColor,
                                onClick = { onSetMode(PlayerMode.KARAOKE_VINYL) },
                            )
                            if (mochiEnabled) {
                                MochiTvMascot(
                                    size = 46.dp,
                                    isPlaying = playback.isPlaying,
                                    singing = false,
                                    eyeColor = mochiEyeColor,
                                    furSkin = mochiFurSkin,
                                    songAccent = playback.accentColor,
                                    trackTitle = track?.title.orEmpty(),
                                    artistText = track?.artistText.orEmpty(),
                                )
                            }
                        }
                    }
                }
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 42.dp, vertical = 26.dp),
                    verticalArrangement = Arrangement.SpaceBetween,
                ) {
                    // Top bar: Back + Mode switcher (Âm nhạc / Video / Chill Night)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ModePill(
                            label = "Quay lại",
                            icon = Icons.Rounded.ArrowBack,
                            active = false,
                            accent = playback.accentColor,
                            onClick = onBack,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            ModePill(
                                label = "Âm nhạc & Karaoke",
                                icon = Icons.Rounded.MusicNote,
                                active = playback.mode == PlayerMode.KARAOKE_VINYL,
                                accent = playback.accentColor,
                                onClick = { onSetMode(PlayerMode.KARAOKE_VINYL) },
                            )
                            ModePill(
                                label = playback.singPreset.label,
                                icon = Icons.Rounded.GraphicEq,
                                active = playback.singPreset.enabled,
                                accent = playback.accentColor,
                                onClick = onCycleSing,
                            )
                            if (playback.hasVideoStream) {
                                ModePill(
                                    label = "Video MV",
                                    icon = Icons.Rounded.OndemandVideo,
                                    active = playback.mode == PlayerMode.VIDEO_MV,
                                    accent = playback.accentColor,
                                    onClick = { onSetMode(PlayerMode.VIDEO_MV) },
                                )
                            }
                            ModePill(
                                label = "Chill Night",
                                icon = Icons.Rounded.Bedtime,
                                active = false,
                                accent = playback.accentColor,
                                onClick = { onSetMode(PlayerMode.CHILL_NIGHT) },
                            )
                        }
                    }

                    // Center stage: Turntable left + Living-room Glowing Karaoke right
                    if (playback.mode == PlayerMode.KARAOKE_VINYL) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .weight(1f)
                                .padding(vertical = 18.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(
                                modifier = Modifier.weight(0.45f),
                                horizontalAlignment = Alignment.CenterHorizontally,
                            ) {
                                TurntableVisual(
                                    posterUrl = track?.thumb,
                                    isPlaying = playback.isPlaying,
                                    accent = playback.accentColor,
                                )
                                Spacer(Modifier.height(22.dp))
                                Text(
                                    text = track?.title ?: "Chưa chọn bài hát",
                                    color = MuzizColors.TextPrimary,
                                    fontSize = 24.sp,
                                    fontWeight = FontWeight.ExtraBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    text = track?.artistText ?: "",
                                    color = MuzizColors.TextSecondary,
                                    fontSize = 15.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (playback.error != null) {
                                    Spacer(Modifier.height(6.dp))
                                    Text(
                                        text = playback.error,
                                        color = MuzizColors.TrendDown,
                                        fontSize = 12.sp,
                                    )
                                }
                            }
                            Spacer(Modifier.width(34.dp))
                            KaraokeLyricsPanel(
                                lyrics = playback.lyrics,
                                loading = playback.lyricsLoading,
                                positionMs = playback.positionMs,
                                accent = playback.accentColor,
                                modifier = Modifier
                                    .weight(0.55f)
                                    .fillMaxHeight(),
                            )
                        }
                    } else {
                        Spacer(Modifier.weight(1f))
                    }

                    // Bottom Liquid Glass Transport & Progress Dock
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(24.dp))
                            .background(MuzizColors.GlassTier3)
                            .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(24.dp))
                            .padding(horizontal = 24.dp, vertical = 14.dp),
                    ) {
                        val progress = if (playback.durationMs > 0L) {
                            (playback.positionMs.toFloat() / playback.durationMs.toFloat()).coerceIn(0f, 1f)
                        } else 0f

                        LinearProgressIndicator(
                            progress = { progress },
                            color = playback.accentColor,
                            trackColor = Color(0x33FFFFFF),
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(5.dp)
                                .clip(RoundedCornerShape(999.dp)),
                        )
                        Spacer(Modifier.height(10.dp))
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(
                                text = "${fmtTime(playback.positionMs)} / ${fmtTime(playback.durationMs)}",
                                color = MuzizColors.TextSecondary,
                                fontSize = 13.sp,
                            )

                            Row(
                                horizontalArrangement = Arrangement.spacedBy(14.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                ControlCircle(Icons.Rounded.SkipPrevious, "Bài trước", playback.accentColor, false, onPrevious)
                                if (playback.isBuffering) {
                                    CircularProgressIndicator(
                                        color = playback.accentColor,
                                        strokeWidth = 3.dp,
                                        modifier = Modifier.size(44.dp),
                                    )
                                } else {
                                    ControlCircle(
                                        if (playback.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                                        "Phát / Tạm dừng",
                                        playback.accentColor,
                                        true,
                                        onTogglePlay,
                                    )
                                }
                                ControlCircle(Icons.Rounded.SkipNext, "Bài tiếp", playback.accentColor, false, onNext)
                                ControlCircle(
                                    if (isLiked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
                                    "Thích",
                                    if (isLiked) MuzizColors.HeartCrimson else playback.accentColor,
                                    false,
                                    onToggleLike,
                                )
                            }

                            if (mochiEnabled) {
                                MochiTvMascot(
                                    size = 44.dp,
                                    isPlaying = playback.isPlaying,
                                    singing = playback.lyrics?.synced == true,
                                    eyeColor = mochiEyeColor,
                                    furSkin = mochiFurSkin,
                                    songAccent = playback.accentColor,
                                    trackTitle = track?.title.orEmpty(),
                                    artistText = track?.artistText.orEmpty(),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TurntableVisual(
    posterUrl: String?,
    isPlaying: Boolean,
    accent: Color,
    sizeScale: Float = 1f,
) {
    val inf = rememberInfiniteTransition(label = "vinyl")
    val spin by inf.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(tween(9500, easing = LinearEasing)),
        label = "spin",
    )
    val vinylSize = (240 * sizeScale).dp
    val sleeveSize = (210 * sizeScale).dp

    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .width((350 * sizeScale).dp)
            .height((260 * sizeScale).dp),
    ) {
        // Spinning Vinyl disc on right
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .offset(x = (54 * sizeScale).dp)
                .size(vinylSize)
                .rotate(if (isPlaying) spin else 0f)
                .clip(CircleShape)
                .background(Color(0xFF101016))
                .border(2.dp, Color(0x33FFFFFF), CircleShape),
        ) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val c = center
                for (r in listOf(0.46f, 0.39f, 0.32f, 0.25f)) {
                    drawCircle(
                        color = Color(0x22FFFFFF),
                        radius = size.minDimension * r,
                        center = c,
                        style = Stroke(width = 1.4f),
                    )
                }
                drawCircle(accent.copy(alpha = 0.25f), radius = size.minDimension * 0.21f, center = c)
            }
            AsyncImage(
                model = posterUrl,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size((92 * sizeScale).dp)
                    .clip(CircleShape),
            )
            Box(
                modifier = Modifier
                    .size(14.dp)
                    .clip(CircleShape)
                    .background(Color(0xFF0A0A0F))
                    .border(2.dp, Color(0x88FFFFFF), CircleShape),
            )
        }

        // Tilted Poster Sleeve overlapping left side of disc (signature Muziz look)
        AsyncImage(
            model = posterUrl,
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = Modifier
                .offset(x = (-58 * sizeScale).dp)
                .size(sleeveSize)
                .rotate(-5f)
                .clip(RoundedCornerShape(18.dp))
                .border(1.5.dp, Color(0x44FFFFFF), RoundedCornerShape(18.dp))
                .background(Color(0xFF1B1B28)),
        )
    }
}

@Composable
private fun KaraokeLyricsPanel(
    lyrics: LyricsResult?,
    loading: Boolean,
    positionMs: Long,
    accent: Color,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(24.dp))
            .background(Color(0x5510101A))
            .border(1.dp, MuzizColors.SpecularRim, RoundedCornerShape(24.dp))
            .padding(horizontal = 28.dp, vertical = 22.dp),
    ) {
        when {
            loading -> {
                Column(
                    modifier = Modifier.align(Alignment.Center),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CircularProgressIndicator(color = accent, strokeWidth = 3.dp)
                    Spacer(Modifier.height(12.dp))
                    Text("Đang tìm lời bài hát Karaoke...", color = MuzizColors.TextSecondary, fontSize = 15.sp)
                }
            }
            lyrics == null || lyrics.lines.isEmpty() -> {
                Text(
                    text = "Chưa có lời bài hát cho ca khúc này",
                    color = MuzizColors.TextSecondary,
                    fontSize = 18.sp,
                    modifier = Modifier.align(Alignment.Center),
                )
            }
            else -> {
                val activeIndex = if (lyrics.synced) {
                    lyrics.lines.indexOfLast { positionMs >= it.startMs }.coerceAtLeast(0)
                } else -1
                val listState = rememberLazyListState()
                LaunchedEffect(activeIndex) {
                    if (activeIndex >= 0) {
                        listState.animateScrollToItem((activeIndex - 2).coerceAtLeast(0))
                    }
                }
                LazyColumn(
                    state = listState,
                    contentPadding = PaddingValues(vertical = 36.dp),
                    verticalArrangement = Arrangement.spacedBy(18.dp),
                ) {
                    itemsIndexed(lyrics.lines) { idx, line ->
                        val isActive = idx == activeIndex
                        val isPast = activeIndex >= 0 && idx < activeIndex
                        if (isActive && line.words.isNotEmpty()) {
                            // Word-by-word glowing Karaoke highlight
                            val styled = buildAnnotatedString {
                                line.words.forEach { w ->
                                    val lit = positionMs >= w.startMs
                                    withStyle(
                                        SpanStyle(
                                            color = if (lit) Color.White else Color(0x66FFFFFF),
                                            fontWeight = FontWeight.ExtraBold,
                                        ),
                                    ) {
                                        append(w.text)
                                    }
                                }
                            }
                            Text(
                                text = styled,
                                fontSize = 29.sp,
                                lineHeight = 38.sp,
                            )
                        } else {
                            Text(
                                text = line.text,
                                color = when {
                                    isActive -> Color.White
                                    isPast -> Color(0x55FFFFFF)
                                    else -> Color(0x88FFFFFF)
                                },
                                fontSize = if (isActive) 29.sp else 22.sp,
                                fontWeight = if (isActive) FontWeight.ExtraBold else FontWeight.SemiBold,
                                lineHeight = if (isActive) 38.sp else 30.sp,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ModePill(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    active: Boolean,
    accent: Color,
    onClick: () -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .tvGlassCard(
                accent = accent,
                shape = RoundedCornerShape(999.dp),
                baseFill = if (active) accent.copy(alpha = 0.36f) else MuzizColors.GlassTier2,
                onClick = onClick,
            )
            .padding(horizontal = 16.dp, vertical = 9.dp),
    ) {
        Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(label, color = Color.White, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun ControlCircle(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    accent: Color,
    primary: Boolean,
    onClick: () -> Unit,
) {
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(if (primary) 50.dp else 42.dp)
            .tvGlassCard(
                accent = accent,
                shape = CircleShape,
                baseFill = if (primary) accent else Color(0x22FFFFFF),
                onClick = onClick,
            ),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = label,
            tint = Color.White,
            modifier = Modifier.size(if (primary) 26.dp else 21.dp),
        )
    }
}

private fun fmtTime(ms: Long): String {
    val totalSec = (ms / 1000L).coerceAtLeast(0L)
    val m = totalSec / 60L
    val s = totalSec % 60L
    return "%d:%02d".format(m, s)
}
