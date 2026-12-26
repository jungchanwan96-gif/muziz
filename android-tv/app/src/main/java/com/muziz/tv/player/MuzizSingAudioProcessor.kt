package com.muziz.tv.player

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor.AudioFormat
import androidx.media3.common.audio.AudioProcessor.UnhandledAudioFormatException
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.sign
import kotlin.math.tanh

/**
 * Real-time Apple Music Sing-style vocal attenuation AudioProcessor for Media3 ExoPlayer.
 *
 * Runs directly on decoded stereo PCM (16-bit or 32-bit float) with zero latency:
 * - Preserves sub-bass & kick drum (< 135 Hz) via two cascaded 1-pole low-pass filters on Mid
 * - Orthogonally cancels center vocal band (Mid_high = Mid - Mid_low) down to 0%
 * - Tracks & removes off-center pan leaks collinear with Mid_high without harming wide stereo
 * - Glides wet/dry and vocal level smoothly over ~25 ms so toggling via TV remote is click-free
 */
@OptIn(UnstableApi::class)
class MuzizSingAudioProcessor : BaseAudioProcessor() {

    @Volatile
    var enabled: Boolean = false

    @Volatile
    var vocalLevel: Float = 0.15f

    private var activeFormat: AudioFormat = AudioFormat.NOT_SET
    private var lpAlpha: Float = 0.017f
    private var rampStep: Float = 1f / 1200f

    private var wet: Float = 0f
    private var curVocal: Float = 0.15f
    private var lp1: Float = 0f
    private var lp2: Float = 0f
    private var emaDot: Float = 0f
    private var emaMidSq: Float = 1e-6f

    override fun onConfigure(inputAudioFormat: AudioFormat): AudioFormat {
        val supportedEnc =
            inputAudioFormat.encoding == C.ENCODING_PCM_16BIT ||
                inputAudioFormat.encoding == C.ENCODING_PCM_FLOAT
        if (!supportedEnc || inputAudioFormat.channelCount != 2) {
            activeFormat = AudioFormat.NOT_SET
            return AudioFormat.NOT_SET
        }
        activeFormat = inputAudioFormat
        val sr = inputAudioFormat.sampleRate.coerceAtLeast(8000).toDouble()
        lpAlpha = (1.0 - exp(-2.0 * PI * 135.0 / sr)).toFloat()
        rampStep = (1.0 / (sr * 0.025).coerceAtLeast(1.0)).toFloat()
        return inputAudioFormat
    }

    override fun onFlush() {
        lp1 = 0f
        lp2 = 0f
        emaDot = 0f
        emaMidSq = 1e-6f
        wet = if (enabled) 1f else 0f
        curVocal = vocalLevel.coerceIn(0f, 1f)
    }

    override fun onReset() {
        onFlush()
        activeFormat = AudioFormat.NOT_SET
    }

    override fun queueInput(inputBuffer: ByteBuffer) {
        val remaining = inputBuffer.remaining()
        if (remaining == 0) return

        val targetEnabled = enabled
        val targetVocal = vocalLevel.coerceIn(0f, 1f)

        // Fast zero-CPU pass-through when completely OFF.
        if (!targetEnabled && wet <= 1e-4f) {
            wet = 0f
            curVocal = targetVocal
            val out = replaceOutputBuffer(remaining)
            out.put(inputBuffer)
            out.flip()
            return
        }

        val out = replaceOutputBuffer(remaining)
        when (activeFormat.encoding) {
            C.ENCODING_PCM_16BIT -> processPcm16(inputBuffer, out, targetEnabled, targetVocal)
            C.ENCODING_PCM_FLOAT -> processPcmFloat(inputBuffer, out, targetEnabled, targetVocal)
            else -> out.put(inputBuffer)
        }
        out.flip()
    }

    private fun processPcm16(
        input: ByteBuffer,
        output: ByteBuffer,
        targetEnabled: Boolean,
        targetVocal: Float,
    ) {
        val targetWet = if (targetEnabled) 1f else 0f
        while (input.remaining() >= 4) {
            val l = input.short / 32768f
            val r = input.short / 32768f
            val (ol, or) = processSample(l, r, targetWet, targetVocal)
            output.putShort((ol.coerceIn(-1f, 1f) * 32767f).toInt().toShort())
            output.putShort((or.coerceIn(-1f, 1f) * 32767f).toInt().toShort())
        }
        while (input.hasRemaining()) {
            output.put(input.get())
        }
    }

    private fun processPcmFloat(
        input: ByteBuffer,
        output: ByteBuffer,
        targetEnabled: Boolean,
        targetVocal: Float,
    ) {
        val targetWet = if (targetEnabled) 1f else 0f
        while (input.remaining() >= 8) {
            val l = input.float
            val r = input.float
            val (ol, or) = processSample(l, r, targetWet, targetVocal)
            output.putFloat(ol)
            output.putFloat(or)
        }
        while (input.hasRemaining()) {
            output.put(input.get())
        }
    }

    private inline fun processSample(
        l: Float,
        r: Float,
        targetWet: Float,
        targetVocal: Float,
    ): Pair<Float, Float> {
        val dw = targetWet - wet
        wet = if (abs(dw) <= rampStep) targetWet else wet + sign(dw) * rampStep
        val dv = targetVocal - curVocal
        curVocal = if (abs(dv) <= rampStep) targetVocal else curVocal + sign(dv) * rampStep

        val mid = 0.5f * (l + r)
        val side = 0.5f * (l - r)

        // Two cascaded 1-pole low-pass stages keep <135 Hz sub-bass & kick drum intact.
        lp1 += lpAlpha * (mid - lp1)
        lp2 += lpAlpha * (lp1 - lp2)
        val midLow = lp2
        val midVocal = mid - midLow

        // Adaptive off-center pan leak tracker (`Re(S * M_vocal) / |M_vocal|^2`).
        emaDot = 0.996f * emaDot + 0.004f * (side * midVocal)
        emaMidSq = 0.996f * emaMidSq + 0.004f * (midVocal * midVocal)
        val pan = (emaDot / (emaMidSq + 1e-7f)).coerceIn(-0.32f, 0.32f)

        val removal = (1f - curVocal).coerceIn(0f, 1f)
        val midOut = midLow + midVocal * (1f - removal)
        val sideClean = (side - pan * removal * midVocal) * (1f + 0.12f * removal)

        val rawL = midOut + sideClean
        val rawR = midOut - sideClean
        val wetL = if (abs(rawL) > 0.92f) tanh(rawL.toDouble()).toFloat() else rawL
        val wetR = if (abs(rawR) > 0.92f) tanh(rawR.toDouble()).toFloat() else rawR

        val w = wet
        val outL = l * (1f - w) + wetL * w
        val outR = r * (1f - w) + wetR * w
        return Pair(outL, outR)
    }
}
