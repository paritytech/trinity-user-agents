package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min

object IdBarMetrics {
    val BarHeight = 44.dp
    val ControlSize = 40.dp
    val HitArea = 44.dp
    val SideMargin = 10.dp
    val Gap = 8.dp
    val InsetGap = 8.dp
    val ContentInset = BarHeight + InsetGap
    val IconCircle = 32.dp
    val GlyphSize = 24.dp
    val LogoSize = 22.dp
    val ScrimHeight = 102.dp
    const val ScrimTopAlpha = 0.62f
    const val IconCircleAlpha = 0.1f
    val MenuRowHeight = 40.dp
    val ProductMenuWidth = 280.dp
    val PopoverWidth = 260.dp
    val MenuGapUnderBar = 6.dp
    val MenuBottomClearance = 12.dp
    val PopoverRowHeight = 32.dp
    val PopoverRowHeightWithLine = 48.dp
    val PopoverIconSize = 16.dp
    val PopoverIndicatorWidth = 14.dp
    val PopoverLineEndGap = 12.dp
    val SignalBarWidth = 2.dp
    val SignalBarsHeight = 12.dp
    val StatusRingStroke = 3.dp
    val StatusDotSize = 3.dp
    val StatusDotClearance = 2.dp
    val StatusGlyphSize = 12.dp

    // WCAG 2 AA minimum for body text.
    const val MinTextContrast = 4.5f

    private const val LUMINANCE_OFFSET = 0.05f
    private const val MIX_STEPS = 20

    fun pillMaxWidth(screenWidth: Dp, trailingButtons: Int, hasBack: Boolean): Dp {
        val slot = ControlSize + Gap
        val back = if (hasBack) slot else 0.dp
        return (screenWidth - SideMargin * 2 - slot - slot * trailingButtons - back).coerceAtLeast(0.dp)
    }

    val menuOffset: DpOffset
        get() = DpOffset(0.dp, (BarHeight - ControlSize) / 2 + MenuGapUnderBar)

    fun scrimAlphaAt(offset: Dp): Float = ScrimTopAlpha * (1f - (offset / ScrimHeight).coerceIn(0f, 1f))

    fun contrastRatio(foreground: Color, background: Color): Float {
        val first = foreground.luminance()
        val second = background.luminance()
        return (max(first, second) + LUMINANCE_OFFSET) / (min(first, second) + LUMINANCE_OFFSET)
    }

    fun mixForContrast(color: Color, toward: Color, background: Color, target: Float = MinTextContrast): Color =
        (0..MIX_STEPS).asSequence()
            .map { step -> lerp(color, toward, step.toFloat() / MIX_STEPS) }
            .firstOrNull { contrastRatio(it, background) >= target }
            ?: toward
}
