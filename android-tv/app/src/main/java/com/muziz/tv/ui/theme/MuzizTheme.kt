package com.muziz.tv.ui.theme

import android.os.Build
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage

object MuzizColors {
    val CanvasBase = Color(0xFF09090E)
    val GlassTier1 = Color(0xCC12121C)
    val GlassTier2 = Color(0x99191926)
    val GlassTier3 = Color(0xDD1F1F2E)
    val SpecularRim = Color(0x26FFFFFF)
    val TextPrimary = Color(0xFFF5F5F8)
    val TextSecondary = Color(0xA6F5F5F8)
    val TextMeta = Color(0x78F5F5F8)
    val TrendUp = Color(0xFF34D399)
    val TrendDown = Color(0xFFF87171)
    val HeartCrimson = Color(0xFFFF375F)
    val BrandViolet = Color(0xFFA855F7)
    val BrandCyan = Color(0xFF38BDF8)
}

@Composable
fun MuzizTvTheme(
    accent: Color = MuzizColors.BrandViolet,
    content: @Composable () -> Unit,
) {
    val scheme = darkColorScheme(
        primary = accent,
        secondary = MuzizColors.BrandCyan,
        background = MuzizColors.CanvasBase,
        surface = MuzizColors.GlassTier2,
        onBackground = MuzizColors.TextPrimary,
        onSurface = MuzizColors.TextPrimary,
    )
    MaterialTheme(colorScheme = scheme, content = content)
}

/**
 * Adaptive 4-tier Liquid Glass Ambient Canvas:
 * - Android 12+ (API 31+): Hardware GPU RenderEffect blur over poster art.
 * - Android 8–11 (API 26–30): Ultra-lightweight radial ambient glow + tinted frosted wash
 *   so 2GB RAM TVs stay locked at 60fps during remote scrolling.
 */
@Composable
fun AdaptiveLiquidGlassBackdrop(
    posterUrl: String?,
    accent: Color,
    secondaryAccent: Color,
    dimmed: Boolean = false,
    content: @Composable BoxScope.() -> Unit,
) {
    val animatedAccent by animateColorAsState(accent, tween(900), label = "accent")
    val animatedSecondary by animateColorAsState(secondaryAccent, tween(900), label = "secondary")
    val washAlpha = if (dimmed) 0.84f else 0.68f

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(MuzizColors.CanvasBase),
    ) {
        if (!posterUrl.isNullOrBlank() && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            AsyncImage(
                model = posterUrl,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .fillMaxSize()
                    .blur(radius = 84.dp),
            )
        }
        // Soft dynamic radial poster glow (used on all API levels; primary visual on API 26-30).
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(
                    Brush.radialGradient(
                        colors = listOf(
                            animatedAccent.copy(alpha = if (dimmed) 0.24f else 0.36f),
                            animatedSecondary.copy(alpha = if (dimmed) 0.12f else 0.18f),
                            MuzizColors.CanvasBase.copy(alpha = 0.96f),
                        ),
                        center = Offset(320f, 180f),
                        radius = 1200f,
                    ),
                )
                .background(Color(0xFF09090E).copy(alpha = washAlpha)),
        )
        content()
    }
}

/**
 * Apple TV / Muziz D-Pad Focusable Glass surface:
 * Scales smoothly on focus with glowing dynamic accent specular rim.
 */
fun Modifier.tvGlassCard(
    accent: Color,
    shape: Shape = RoundedCornerShape(16.dp),
    baseFill: Color = MuzizColors.GlassTier2,
    focusScale: Float = 1.045f,
    borderWidth: Dp = 1.dp,
    onFocused: (() -> Unit)? = null,
    onClick: () -> Unit,
): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    val scale by animateFloatAsState(
        targetValue = if (focused) focusScale else 1f,
        animationSpec = spring(dampingRatio = 0.78f, stiffness = 420f),
        label = "tvScale",
    )
    val fill = if (focused) accent.copy(alpha = 0.22f) else baseFill
    val borderColor = if (focused) Color.White.copy(alpha = 0.85f) else MuzizColors.SpecularRim

    this
        .scale(scale)
        .clip(shape)
        .background(fill)
        .border(if (focused) 2.dp else borderWidth, borderColor, shape)
        .onFocusChanged {
            focused = it.isFocused
            if (it.isFocused) onFocused?.invoke()
        }
        .focusable()
        .clickable(onClick = onClick)
}
