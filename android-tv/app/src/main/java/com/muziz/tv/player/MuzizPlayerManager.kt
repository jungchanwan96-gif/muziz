package com.muziz.tv.player

import android.content.Context
import android.graphics.drawable.BitmapDrawable
import androidx.annotation.OptIn
import androidx.compose.ui.graphics.Color
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.palette.graphics.Palette
import coil.ImageLoader
import coil.request.ImageRequest
import coil.request.SuccessResult
import com.muziz.tv.core.LyricsResult
import com.muziz.tv.core.MuzizRepository
import com.muziz.tv.core.ResolvedStream
import com.muziz.tv.core.Track
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class PlayerMode {
    KARAOKE_VINYL,
    VIDEO_MV,
    CHILL_NIGHT,
}

enum class SingPreset(val label: String, val enabled: Boolean, val vocalLevel: Float) {
    OFF("Sing: Tắt", false, 1.0f),
    KARAOKE("Sing: Không lời 0%", true, 0.0f),
    GUIDE("Sing: Dẫn giọng 15%", true, 0.15f),
    LIGHT("Sing: Nhẹ 45%", true, 0.45f),
}

data class PlaybackUiState(
    val currentTrack: Track? = null,
    val queue: List<Track> = emptyList(),
    val queueIndex: Int = -1,
    val isPlaying: Boolean = false,
    val isBuffering: Boolean = false,
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
    val mode: PlayerMode = PlayerMode.KARAOKE_VINYL,
    val singPreset: SingPreset = SingPreset.OFF,
    val hasVideoStream: Boolean = false,
    val lyrics: LyricsResult? = null,
    val lyricsLoading: Boolean = false,
    val accentColor: Color = Color(0xFFA855F7),
    val secondaryAccent: Color = Color(0xFF38BDF8),
    val error: String? = null,
)

@OptIn(UnstableApi::class)
class MuzizPlayerManager(
    private val context: Context,
    private val repo: MuzizRepository,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val imageLoader = ImageLoader(context)
    private val singProcessor = MuzizSingAudioProcessor()

    private val renderersFactory = object : DefaultRenderersFactory(context) {
        override fun buildAudioSink(
            context: Context,
            enableFloatOutput: Boolean,
            enableAudioTrackPlaybackParams: Boolean,
        ): AudioSink {
            return DefaultAudioSink.Builder(context)
                .setEnableFloatOutput(enableFloatOutput)
                .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
                .setAudioProcessors(arrayOf(singProcessor))
                .build()
        }
    }

    val exoPlayer: ExoPlayer = ExoPlayer.Builder(context, renderersFactory)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                .build(),
            true,
        )
        .setHandleAudioBecomingNoisy(true)
        .build()

    private val _state = MutableStateFlow(PlaybackUiState())
    val state: StateFlow<PlaybackUiState> = _state.asStateFlow()

    private var activeStream: ResolvedStream? = null
    private var loadJob: Job? = null
    private var lyricsJob: Job? = null
    private var paletteJob: Job? = null

    init {
        exoPlayer.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                _state.value = _state.value.copy(isPlaying = isPlaying)
            }

            override fun onPlaybackStateChanged(playbackState: Int) {
                val buffering = playbackState == Player.STATE_BUFFERING
                val dur = exoPlayer.duration.takeIf { it > 0 } ?: _state.value.durationMs
                _state.value = _state.value.copy(isBuffering = buffering, durationMs = dur)
                if (playbackState == Player.STATE_ENDED) {
                    skipNext()
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                _state.value = _state.value.copy(
                    isBuffering = false,
                    error = "Không phát được nguồn hiện tại (${error.errorCodeName}), đang thử nguồn dự phòng...",
                )
                // If HLS video errored, fall back smoothly to direct audio stream.
                val stream = activeStream
                if (_state.value.mode == PlayerMode.VIDEO_MV && stream?.audioUrl != null) {
                    _state.value = _state.value.copy(mode = PlayerMode.KARAOKE_VINYL)
                    prepareMedia(stream, preferVideo = false, resumePosMs = exoPlayer.currentPosition)
                }
            }
        })

        // Smooth 20Hz position ticker for Karaoke lyric highlighting & progress bar.
        scope.launch {
            while (isActive) {
                if (exoPlayer.isPlaying || _state.value.isBuffering) {
                    val pos = exoPlayer.currentPosition.coerceAtLeast(0L)
                    val dur = exoPlayer.duration.takeIf { it > 0 } ?: _state.value.durationMs
                    _state.value = _state.value.copy(positionMs = pos, durationMs = dur)
                }
                delay(50L)
            }
        }
    }

    fun playTrack(
        track: Track,
        list: List<Track> = emptyList(),
        startIndex: Int = 0,
        preferVideo: Boolean = false,
    ) {
        val queue = if (list.isNotEmpty()) list else listOf(track)
        val idx = if (list.isNotEmpty()) startIndex.coerceIn(0, queue.lastIndex) else 0
        _state.value = _state.value.copy(
            queue = queue,
            queueIndex = idx,
            mode = if (preferVideo) PlayerMode.VIDEO_MV else _state.value.mode,
            error = null,
        )
        startAt(idx, forceVideo = preferVideo)
        // If playing a single track, fetch Muziz Radio automatically in the background.
        if (queue.size == 1) {
            scope.launch {
                val radio = repo.getRadio(track.id).getOrDefault(emptyList())
                val cur = _state.value
                if (cur.currentTrack?.id == track.id && cur.queue.size == 1 && radio.isNotEmpty()) {
                    val merged = listOf(track) + radio.filter { it.id != track.id }
                    _state.value = cur.copy(queue = merged, queueIndex = 0)
                }
            }
        }
    }

    fun startAt(index: Int, forceVideo: Boolean = false) {
        val q = _state.value.queue
        if (index !in q.indices) return
        val track = q[index]
        activeStream = null
        val wantMode = if (forceVideo || _state.value.mode == PlayerMode.VIDEO_MV) {
            PlayerMode.VIDEO_MV
        } else if (_state.value.mode == PlayerMode.CHILL_NIGHT) {
            PlayerMode.CHILL_NIGHT
        } else {
            PlayerMode.KARAOKE_VINYL
        }

        _state.value = _state.value.copy(
            currentTrack = track,
            queueIndex = index,
            isBuffering = true,
            positionMs = 0L,
            durationMs = (track.durationSecs?.toLong() ?: 0L) * 1000L,
            mode = wantMode,
            hasVideoStream = false,
            lyrics = null,
            lyricsLoading = true,
            error = null,
        )

        extractPalette(track.thumb)
        fetchLyricsFor(track)

        loadJob?.cancel()
        loadJob = scope.launch {
            val res = repo.resolveStream(track.id)
            res.onSuccess { stream ->
                if (_state.value.currentTrack?.id != track.id) return@onSuccess
                activeStream = stream
                val hasVideo = !stream.videoHlsUrl.isNullOrBlank() || !stream.videoMp4Url.isNullOrBlank()
                val effectiveMode = if (_state.value.mode == PlayerMode.VIDEO_MV && !hasVideo) {
                    PlayerMode.KARAOKE_VINYL
                } else {
                    _state.value.mode
                }
                _state.value = _state.value.copy(
                    mode = effectiveMode,
                    hasVideoStream = hasVideo,
                    durationMs = stream.durationMs.takeIf { it > 0 } ?: _state.value.durationMs,
                )
                prepareMedia(stream, preferVideo = effectiveMode == PlayerMode.VIDEO_MV, resumePosMs = 0L)
            }.onFailure { err ->
                if (_state.value.currentTrack?.id != track.id) return@onFailure
                _state.value = _state.value.copy(
                    isBuffering = false,
                    error = err.message ?: "Không tải được luồng phát",
                )
            }
        }
    }

    @OptIn(UnstableApi::class)
    private fun prepareMedia(stream: ResolvedStream, preferVideo: Boolean, resumePosMs: Long) {
        val dataSourceFactory = DefaultHttpDataSource.Factory()
            .setUserAgent(stream.userAgent.ifBlank { "Mozilla/5.0" })
            .setAllowCrossProtocolRedirects(true)
            .setConnectTimeoutMs(12_000)
            .setReadTimeoutMs(15_000)

        val chosenUrl: String?
        val isHls: Boolean
        if (preferVideo) {
            when {
                !stream.videoHlsUrl.isNullOrBlank() -> {
                    chosenUrl = stream.videoHlsUrl
                    isHls = true
                }
                !stream.videoMp4Url.isNullOrBlank() -> {
                    chosenUrl = stream.videoMp4Url
                    isHls = false
                }
                else -> {
                    chosenUrl = stream.audioUrl
                    isHls = false
                }
            }
        } else {
            // Audio mode: prefer direct Opus/AAC; fall back to HLS when direct is absent.
            when {
                !stream.audioUrl.isNullOrBlank() -> {
                    chosenUrl = stream.audioUrl
                    isHls = false
                }
                !stream.videoHlsUrl.isNullOrBlank() -> {
                    chosenUrl = stream.videoHlsUrl
                    isHls = true
                }
                else -> {
                    chosenUrl = stream.videoMp4Url
                    isHls = false
                }
            }
        }

        if (chosenUrl.isNullOrBlank()) {
            _state.value = _state.value.copy(isBuffering = false, error = "Không tìm thấy URL phát")
            return
        }

        val mediaItem = MediaItem.fromUri(chosenUrl)
        val source = if (isHls || chosenUrl.contains(".m3u8")) {
            HlsMediaSource.Factory(dataSourceFactory).createMediaSource(mediaItem)
        } else {
            runCatching {
                ProgressiveMediaSource.Factory(dataSourceFactory).createMediaSource(mediaItem)
            }.getOrElse {
                DefaultMediaSourceFactory(dataSourceFactory).createMediaSource(mediaItem)
            }
        }

        exoPlayer.setMediaSource(source)
        exoPlayer.prepare()
        if (resumePosMs > 500L) {
            exoPlayer.seekTo(resumePosMs)
        }
        exoPlayer.playWhenReady = true
    }

    fun setMode(mode: PlayerMode) {
        val prev = _state.value.mode
        if (prev == mode) return
        val stream = activeStream
        val wasVideo = prev == PlayerMode.VIDEO_MV
        val wantVideo = mode == PlayerMode.VIDEO_MV
        if (wantVideo && !_state.value.hasVideoStream) return
        _state.value = _state.value.copy(mode = mode)
        if (stream != null && wasVideo != wantVideo) {
            prepareMedia(stream, preferVideo = wantVideo, resumePosMs = exoPlayer.currentPosition)
        }
    }

    fun cycleSingPreset() {
        val next = when (_state.value.singPreset) {
            SingPreset.OFF -> SingPreset.KARAOKE
            SingPreset.KARAOKE -> SingPreset.GUIDE
            SingPreset.GUIDE -> SingPreset.LIGHT
            SingPreset.LIGHT -> SingPreset.OFF
        }
        singProcessor.enabled = next.enabled
        singProcessor.vocalLevel = next.vocalLevel
        _state.value = _state.value.copy(singPreset = next)
    }

    fun togglePlayPause() {
        if (exoPlayer.isPlaying) {
            exoPlayer.pause()
        } else {
            exoPlayer.play()
        }
    }

    fun seekBy(deltaMs: Long) {
        val dur = exoPlayer.duration.takeIf { it > 0 } ?: _state.value.durationMs
        val target = (exoPlayer.currentPosition + deltaMs).coerceIn(0L, dur.coerceAtLeast(0L))
        exoPlayer.seekTo(target)
        _state.value = _state.value.copy(positionMs = target)
    }

    fun seekTo(positionMs: Long) {
        exoPlayer.seekTo(positionMs.coerceAtLeast(0L))
        _state.value = _state.value.copy(positionMs = positionMs.coerceAtLeast(0L))
    }

    fun skipNext() {
        val q = _state.value.queue
        val next = _state.value.queueIndex + 1
        if (next in q.indices) {
            startAt(next)
        }
    }

    fun skipPrevious() {
        if (exoPlayer.currentPosition > 4000L) {
            seekTo(0L)
            return
        }
        val prev = _state.value.queueIndex - 1
        if (prev >= 0) {
            startAt(prev)
        } else {
            seekTo(0L)
        }
    }

    private fun fetchLyricsFor(track: Track) {
        lyricsJob?.cancel()
        lyricsJob = scope.launch {
            val res = repo.getLyrics(track)
            if (_state.value.currentTrack?.id == track.id) {
                _state.value = _state.value.copy(lyrics = res, lyricsLoading = false)
            }
        }
    }

    private fun extractPalette(thumbUrl: String) {
        if (thumbUrl.isBlank()) return
        paletteJob?.cancel()
        paletteJob = scope.launch(Dispatchers.IO) {
            val req = ImageRequest.Builder(context)
                .data(thumbUrl)
                .allowHardware(false)
                .size(96)
                .build()
            val result = imageLoader.execute(req)
            val bmp = ((result as? SuccessResult)?.drawable as? BitmapDrawable)?.bitmap ?: return@launch
            val palette = Palette.from(bmp).generate()
            val vibrant = palette.getVibrantColor(palette.getDominantColor(0xFFA855F7.toInt()))
            val secondary = palette.getLightVibrantColor(palette.getMutedColor(0xFF38BDF8.toInt()))
            withContext(Dispatchers.Main.immediate) {
                _state.value = _state.value.copy(
                    accentColor = Color(vibrant),
                    secondaryAccent = Color(secondary),
                )
            }
        }
    }

    fun release() {
        loadJob?.cancel()
        lyricsJob?.cancel()
        paletteJob?.cancel()
        exoPlayer.release()
    }
}
