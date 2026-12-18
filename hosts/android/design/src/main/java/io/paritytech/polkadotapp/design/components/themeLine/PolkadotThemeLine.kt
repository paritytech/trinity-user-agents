package io.paritytech.polkadotapp.design.components.themeLine

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.draw.innerShadow
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.roundToInt

private val PillWidth = 116.dp
private val PillHeight = 42.dp
private val PillInset = 4.dp

/** The line takes a press 12 dp above and below the pill, while taking only the pill's height in the layout. */
private val TouchHeight = 66.dp
private val LineHeight = 9.dp
private val PieceGap = 3.dp
private val ControlSize = 34.dp
private val GlyphSize = 18.dp
private val LensLift = 58.dp

@Immutable
data class ThemeLineLabels(
    val colour: String,
    val light: String,
    val dark: String
)

/**
 * The theme line with the pill that rides it: Light, the chosen colour, Dark. The pill meets the ends of the line like
 * a soft body: it squashes against an end it reaches, stretches toward a finger pulled on past it, and springs back
 * when let go.
 *
 * One touch does one thing. A tap on Light or Dark picks that side; a touch that moves drags the pill wherever it
 * began, Light and Dark included, and holds it where the finger took it; a tap on the bare line glides the pill there.
 * While a finger drags, the knob's colour rises above it, so the colour under the thumb stays in sight.
 */
@Composable
fun PolkadotThemeLine(
    state: ThemeLineState,
    labels: ThemeLineLabels,
    modifier: Modifier = Modifier,
    onKnobPositioned: (centerInRoot: Offset) -> Unit = {}
) {
    BoxWithConstraints(
        modifier = modifier
            .fillMaxWidth()
            .height(PillHeight)
    ) {
        val density = LocalDensity.current
        val haptics = LocalHapticFeedback.current
        val scope = rememberCoroutineScope()
        val pillWidthPx = with(density) { PillWidth.toPx() }
        val travelPx = maxOf(1f, constraints.maxWidth - pillWidthPx)

        val shownPosition = remember { Animatable(state.position.toFloat()) }
        val pull = remember { Animatable(0f) }
        val bump = remember { Animatable(0f) }
        var bumpedEdge by remember { mutableIntStateOf(0) }
        var followsFinger by remember { mutableStateOf(false) }
        var touch by remember { mutableStateOf<LineTouch?>(null) }

        LaunchedEffect(state.position, followsFinger) {
            if (followsFinger) {
                shownPosition.snapTo(state.position.toFloat())
            } else {
                shownPosition.animateTo(state.position.toFloat(), spring(dampingRatio = 1f, stiffness = 500f))
            }
        }
        LaunchedEffect(state.anchorArrivals) {
            if (state.anchorArrivals > 0) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
        }

        fun bumpIfReachingEnd(previous: Double, position: Double, glides: Boolean) {
            fun end(at: Double) = if (at <= 0.02) -1 else if (at >= 0.98) 1 else 0
            val edge = end(position)
            if (edge == 0 || end(previous) == edge) return
            scope.launch {
                if (glides) delay(220)
                bumpedEdge = edge
                haptics.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
                bump.animateTo(1f, tween(durationMillis = 100, easing = EaseOut))
                bump.animateTo(0f, spring(dampingRatio = 1f, stiffness = 1000f))
            }
        }

        LinePieces(
            state = state,
            travelPx = travelPx,
            modifier = Modifier
                .fillMaxWidth()
                .height(LineHeight)
                .align(Alignment.CenterStart)
        )

        Pill(
            state = state,
            labels = labels,
            touch = touch,
            lensShown = followsFinger,
            onKnobPositioned = onKnobPositioned,
            modifier = Modifier
                .align(Alignment.CenterStart)
                .offset {
                    val x = shownPosition.value * travelPx + pull.value * 8.dp.toPx()
                    IntOffset(x.roundToInt(), 0)
                }
                .graphicsLayer {
                    val stretched = pull.value != 0f
                    val amount = abs(pull.value)
                    scaleX = if (stretched) 1 + 0.045f * amount else 1 - 0.03f * bump.value
                    scaleY = if (stretched) 1 - 0.035f * amount else 1 + 0.025f * bump.value
                    val towardRight = if (stretched) pull.value < 0 else bumpedEdge > 0
                    transformOrigin = TransformOrigin(if (towardRight) 1f else 0f, 0.5f)
                }
        )

        Box(
            modifier = Modifier
                .fillMaxWidth()
                .requiredHeight(TouchHeight)
                .pointerInput(travelPx) {
                    val sidePx = (ControlSize + 4.dp).toPx()
                    val pullScalePx = 70.dp.toPx()
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        var current = LineTouch.begin(down.position.x, state.position, travelPx, pillWidthPx, sidePx)
                        touch = current

                        fun follow(x: Float) {
                            val raw = (x - current.grab - pillWidthPx / 2) / travelPx
                            val previous = state.position
                            state.drag(raw.toDouble())
                            bumpIfReachingEnd(previous, state.position, glides = !followsFinger)
                            val side = if (raw < 0) -1f else if (raw > 1) 1f else 0f
                            val past = if (side < 0) -raw else raw - 1
                            val target = if (side == 0f) 0f else side * (1 - exp(-past * travelPx / pullScalePx))
                            scope.launch { pull.snapTo(target) }
                        }

                        if (current.target == LineTouch.Target.Line) follow(down.position.x)

                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            val slop = current.slop.toPx()
                            if (!current.moved && abs(change.position.x - down.position.x) > slop) {
                                current = current.copy(moved = true)
                                touch = current
                                followsFinger = true
                            }
                            if (current.moved || current.target == LineTouch.Target.Line) {
                                change.consume()
                                follow(change.position.x)
                            }
                        }

                        touch = null
                        followsFinger = false
                        scope.launch { pull.animateTo(0f, spring(dampingRatio = 0.5f, stiffness = 340f)) }
                        when {
                            current.picksSide -> {
                                val night = current.target == LineTouch.Target.Dark
                                if (night != state.night) {
                                    state.selectNight(night)
                                    haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                                }
                            }
                            current.target == LineTouch.Target.Pill && !current.moved -> Unit
                            else -> state.endDrag()
                        }
                    }
                }
        )
    }
}

/** What a touch began on, and how far from the knob's centre it took hold of the pill. */
private data class LineTouch(
    val target: Target,
    val grab: Float,
    val moved: Boolean
) {
    enum class Target { Light, Dark, Pill, Line }

    /** Light and Dark wait longer before a touch becomes a drag, so a tap a little off still picks the side. */
    val slop get() = if (target == Target.Light || target == Target.Dark) 6.dp else 3.dp

    val picksSide get() = !moved && (target == Target.Light || target == Target.Dark)

    companion object {
        /** [sidePx] is a side button, its inset from the pill's edge and a little of the gap to the knob. */
        fun begin(x: Float, position: Double, travelPx: Float, pillWidthPx: Float, sidePx: Float): LineTouch {
            val onPill = x - position.toFloat() * travelPx
            if (onPill !in 0f..pillWidthPx) return LineTouch(Target.Line, grab = 0f, moved = false)
            val grab = onPill - pillWidthPx / 2
            val target = when {
                onPill < sidePx -> Target.Light
                onPill > pillWidthPx - sidePx -> Target.Dark
                else -> Target.Pill
            }
            return LineTouch(target, grab, moved = false)
        }
    }
}

@Composable
private fun LinePieces(
    state: ThemeLineState,
    travelPx: Float,
    modifier: Modifier
) {
    val night = state.night
    Canvas(modifier) {
        val gap = PieceGap.toPx()
        val start = PillWidth.toPx() / 2
        val colourWidth = travelPx * ThemeLine.COLOUR_SHARE.toFloat()
        val whiteWidth = travelPx - 2 * colourWidth
        val radius = CornerRadius(size.height / 2)

        val leftWidth = colourWidth - gap / 2
        drawRoundRect(
            brush = Brush.horizontalGradient(ThemeLine.leftGradient(night), startX = start, endX = start + leftWidth),
            topLeft = Offset(start, 0f),
            size = Size(leftWidth, size.height),
            cornerRadius = radius
        )

        val middleStart = start + colourWidth + gap / 2
        val middleSize = Size(maxOf(0f, whiteWidth - gap), size.height)
        drawRoundRect(
            color = if (night) Color.Black else Color.White,
            topLeft = Offset(middleStart, 0f),
            size = middleSize,
            cornerRadius = radius
        )
        val rim = 1.dp.toPx()
        drawRoundRect(
            color = if (night) Color.White.copy(alpha = 0.28f) else Color.Black.copy(alpha = 0.14f),
            topLeft = Offset(middleStart - rim / 2, -rim / 2),
            size = Size(middleSize.width + rim, middleSize.height + rim),
            cornerRadius = CornerRadius(size.height / 2 + rim / 2),
            style = Stroke(width = rim)
        )

        val rightStart = start + travelPx - leftWidth
        drawRoundRect(
            brush = Brush.horizontalGradient(
                ThemeLine.rightGradient(night),
                startX = rightStart,
                endX = rightStart + leftWidth
            ),
            topLeft = Offset(rightStart, 0f),
            size = Size(leftWidth, size.height),
            cornerRadius = radius
        )
    }
}

@Composable
private fun Pill(
    state: ThemeLineState,
    labels: ThemeLineLabels,
    touch: LineTouch?,
    lensShown: Boolean,
    onKnobPositioned: (Offset) -> Unit,
    modifier: Modifier
) {
    Box(modifier = modifier, contentAlignment = Alignment.Center) {
        Row(
            modifier = Modifier
                .size(PillWidth, PillHeight)
                .pillGlass(state.night)
                .padding(horizontal = PillInset),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            ModeButton(state = state, night = false, label = labels.light, touch = touch)
            Knob(state = state, label = labels.colour, touch = touch, onPositioned = onKnobPositioned)
            ModeButton(state = state, night = true, label = labels.dark, touch = touch)
        }

        Lens(state = state, shown = lensShown)
    }
}

/** Rises from the knob, which sits at the pill's centre, and settles back into it when the finger lets go. */
@Composable
private fun Lens(state: ThemeLineState, shown: Boolean) {
    val rise by animateFloatAsState(
        targetValue = if (shown) 1f else 0f,
        animationSpec = if (shown) spring(dampingRatio = 0.6f, stiffness = 580f) else tween(200, easing = EaseOut),
        label = "lens"
    )
    val ring = if (state.night) Color(red = 0.227f, green = 0.231f, blue = 0.251f) else Color.White
    val shadowAlpha = if (state.night) 0.5f else 0.2f

    Box(
        modifier = Modifier
            .size(ControlSize)
            .graphicsLayer {
                val scale = 0.7f + 0.7f * rise
                scaleX = scale
                scaleY = scale
                translationY = -LensLift.toPx() * rise
                // the colour leaves a little after the lens starts back down
                alpha = (rise * 2).coerceIn(0f, 1f)
                // an offscreen layer would cut the shadows off at the lens's edge while it fades
                compositingStrategy = CompositingStrategy.ModulateAlpha
            }
            .dropShadow(
                shape = CircleShape,
                shadow = Shadow(radius = 8.dp, color = Color.Black, offset = DpOffset(0.dp, 6.dp), alpha = shadowAlpha)
            )
            .dropShadow(
                shape = CircleShape,
                shadow = Shadow(radius = 1.5.dp, color = Color.Black, offset = DpOffset(0.dp, 1.dp), alpha = shadowAlpha)
            )
            .background(state.knobColor, CircleShape)
            .border(3.dp, ring, CircleShape)
    )
}

@Composable
private fun Knob(
    state: ThemeLineState,
    label: String,
    touch: LineTouch?,
    onPositioned: (Offset) -> Unit
) {
    val pressed = touch?.target == LineTouch.Target.Pill || state.isDragging
    val scale by animateFloatAsState(if (pressed) 0.92f else 1f, spring(dampingRatio = 1f, stiffness = 1000f))
    val ring = if (state.night) Color(red = 0.18f, green = 0.184f, blue = 0.2f) else Color.White
    val pressedShade = Color.Black.copy(alpha = if (state.isNeutral) 0f else if (state.night) 0.6f else 0.2f)

    Box(
        modifier = Modifier
            .size(ControlSize)
            .scale(scale)
            .onGloballyPositioned { onPositioned(it.boundsInRoot().center) }
            .dropShadow(
                shape = CircleShape,
                shadow = Shadow(
                    radius = 1.5.dp,
                    color = Color.Black,
                    offset = DpOffset(0.dp, 1.dp),
                    alpha = if (state.isNeutral) 0.2f else 0f
                )
            )
            .background(state.knobColor, CircleShape)
            .innerShadow(
                shape = CircleShape,
                shadow = Shadow(radius = 1.5.dp, color = pressedShade, offset = DpOffset(0.dp, 2.dp))
            )
            .border(2.dp, ring, CircleShape)
            .padding(3.dp)
            .drawBehind { drawKnobGloss() }
            .border(1.5.dp, Color.White.copy(alpha = 0.55f), CircleShape)
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(state.position.toFloat(), 0f..1f)
                setProgress { value ->
                    state.drag(value.toDouble())
                    state.endDrag()
                    true
                }
            }
    )
}

private fun DrawScope.drawKnobGloss() {
    drawCircle(
        brush = Brush.radialGradient(
            colors = listOf(Color.White.copy(alpha = 0.35f), Color.White.copy(alpha = 0.08f)),
            center = Offset(size.width * 0.42f, size.height * 0.3f),
            radius = 16.dp.toPx()
        )
    )
}

/**
 * The side already chosen sits pressed into the pill; the other wears the theme's own far tone, its ink by day and its
 * lightest shade by night, with the paper for the glyph.
 */
@Composable
private fun ModeButton(
    state: ThemeLineState,
    night: Boolean,
    label: String,
    touch: LineTouch?
) {
    val chosen = state.night == night
    val colors = state.theme.colors()
    val held = touch?.let { it.target == (if (night) LineTouch.Target.Dark else LineTouch.Target.Light) && !it.moved }
        ?: false
    val scale by animateFloatAsState(if (held) 0.86f else 1f, spring(dampingRatio = 1f, stiffness = 1000f))

    val fill = when {
        !chosen -> colors.bg.surface.containerInverted.copy(alpha = 0.92f)
        night -> Color(red = 0.055f, green = 0.059f, blue = 0.067f).copy(alpha = 0.8f)
        else -> Color.White.copy(alpha = 0.62f)
    }
    val glyph = when {
        !chosen -> colors.bg.surface.main
        night -> Color(red = 0.957f, green = 0.957f, blue = 0.961f)
        else -> Color(red = 0.118f, green = 0.125f, blue = 0.129f)
    }
    val rim = if (state.night) {
        Brush.verticalGradient(listOf(Color.White.copy(alpha = 0.35f), Color.White.copy(alpha = 0.05f)))
    } else {
        Brush.verticalGradient(listOf(Color.White, Color.White.copy(alpha = 0.2f)))
    }
    val sunk = chosen || held
    val depthAlpha = when {
        sunk && state.night -> 0.7f
        sunk && held -> 0.25f
        sunk -> 0.2f
        state.night -> 0.5f
        else -> 0.2f
    }
    val depth = Shadow(
        radius = 1.5.dp,
        color = Color.Black,
        offset = DpOffset(0.dp, if (sunk) 2.dp else 1.dp),
        alpha = depthAlpha
    )

    Box(
        modifier = Modifier
            .size(ControlSize)
            .scale(scale)
            .then(if (sunk) Modifier else Modifier.dropShadow(CircleShape, depth))
            .background(fill, CircleShape)
            .then(if (sunk) Modifier.innerShadow(CircleShape, depth) else Modifier)
            .border(1.dp, rim, CircleShape)
            .semantics {
                contentDescription = label
                role = Role.Button
                selected = chosen
                onClick {
                    state.selectNight(night)
                    true
                }
            },
        contentAlignment = Alignment.Center
    ) {
        Image(
            imageVector = if (night) ThemeLineIcons.Moon else ThemeLineIcons.Sun,
            contentDescription = null,
            colorFilter = ColorFilter.tint(glyph),
            modifier = Modifier.size(GlyphSize)
        )
    }
}

/** A thin clear body that lets the line through, with a light rim brightest at the top left and bottom right. */
private fun Modifier.pillGlass(night: Boolean): Modifier {
    val stops = if (night) {
        listOf(0.45f to 0f, 0.15f to 0.14f, 0.03f to 0.38f, 0.02f to 0.62f, 0.12f to 0.86f, 0.35f to 1f)
    } else {
        listOf(0.9f to 0f, 0.35f to 0.14f, 0f to 0.38f, 0f to 0.62f, 0.28f to 0.86f, 0.7f to 1f)
    }
    val rim = Brush.linearGradient(
        colorStops = stops.map { (alpha, at) -> at to Color.White.copy(alpha = alpha) }.toTypedArray(),
        start = Offset.Zero,
        end = Offset.Infinite
    )
    val body = if (night) Color(red = 0.165f, green = 0.169f, blue = 0.184f).copy(alpha = 0.38f) else Color.White.copy(alpha = 0.3f)
    return dropShadow(
        shape = CircleShape,
        shadow = Shadow(
            radius = 7.dp,
            color = Color.Black,
            offset = DpOffset(0.dp, 4.dp),
            alpha = if (night) 0.4f else 0.1f
        )
    )
        .background(body, CircleShape)
        .border(1.dp, rim, CircleShape)
}
