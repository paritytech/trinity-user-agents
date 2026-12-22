package io.paritytech.polkadotapp.feature_products_api.presentation.widget

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.node.LayoutModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_products_api.model.JsBlendingMode
import io.paritytech.polkadotapp.feature_products_api.model.JsColor
import io.paritytech.polkadotapp.feature_products_api.model.JsModifier
import io.paritytech.polkadotapp.feature_products_api.model.JsShape

/** Where the parent places a node, which decides the side a node larger than its parent runs past. */
internal val LocalJsPlacement = staticCompositionLocalOf { Alignment.TopStart }

/** [proportional]: the node takes a side it has no size for from the fixed one, as a picture does. */
@Composable
fun List<JsModifier>.toComposeModifier(proportional: Boolean = false): Modifier =
    orderedForCompose().fold(keepingFixedSize(proportional)) { acc, modifier ->
        acc.then(modifier.toComposeModifier())
    }

/**
 * Compose shrinks a fixed size to what the parent has. iOS keeps it, places the node as the parent
 * aligns it and lets the card cut off the rest, so a picture larger than its card keeps its scale.
 * The parent still sees the space it has, so the nodes around it do not move.
 *
 * A product can ask for any size, so nothing grows past the screen, which also bounds the pictures decoded for it.
 */
@Composable
private fun List<JsModifier>.keepingFixedSize(proportional: Boolean): Modifier {
    val width = fixedWidth() || (proportional && fixedHeight() && !hasWidth())
    val height = fixedHeight() || (proportional && fixedWidth() && !hasHeight())
    if (!width && !height) return Modifier

    val screen = LocalContext.current.resources.displayMetrics.let { maxOf(it.widthPixels, it.heightPixels) }
    return Modifier.then(FixedSizeElement(width, height, LocalJsPlacement.current, screen))
}

private data class FixedSizeElement(
    val width: Boolean,
    val height: Boolean,
    val placement: Alignment,
    val screen: Int,
) : ModifierNodeElement<FixedSizeNode>() {
    override fun create() = FixedSizeNode(this)

    override fun update(node: FixedSizeNode) {
        node.element = this
    }
}

private class FixedSizeNode(var element: FixedSizeElement) : Modifier.Node(), LayoutModifierNode {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val content = measurable.measure(
            constraints.copy(
                maxWidth = if (element.width) maxOf(constraints.maxWidth, element.screen) else constraints.maxWidth,
                maxHeight = if (element.height) maxOf(constraints.maxHeight, element.screen) else constraints.maxHeight,
            ),
        )
        val space = IntSize(constraints.constrainWidth(content.width), constraints.constrainHeight(content.height))
        return layout(space.width, space.height) {
            content.place(element.placement.align(IntSize(content.width, content.height), space, layoutDirection))
        }
    }

    // The room a node is placed in is not the size its content is asked about, which its fixed size decides.
    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int) =
        measurable.minIntrinsicWidth(height)

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int) =
        measurable.maxIntrinsicWidth(height)

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int) =
        measurable.minIntrinsicHeight(width)

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int) =
        measurable.maxIntrinsicHeight(width)
}

/**
 * Compose applies modifiers outside-in, and each one covers only what the ones after it draw.
 * Opacity and blending therefore have to come before the background and border, or a faded node
 * keeps an opaque background and a blended one never blends the surface it paints.
 *
 * The rest follows the frame: margin outside, then the surface, then the content's padding and size.
 * A shaped background also clips the content to its shape, after the border so the border stays whole.
 */
internal fun List<JsModifier>.orderedForCompose(): List<JsModifier> = (this + backgroundClips()).sortedWith(
    compareBy {
        when (it) {
            is JsModifier.Margin -> 0
            is JsModifier.Opacity -> 1
            is JsModifier.BlendingMode -> 2
            is JsModifier.Background -> 3
            is JsModifier.Border -> 4
            is JsModifier.Clip -> 5
            is JsModifier.Padding -> 6
            is JsModifier.Size -> 7
            is JsModifier.FillMaxWidth -> 8
            is JsModifier.FillMaxHeight -> 9
        }
    }
)

private fun List<JsModifier>.backgroundClips(): List<JsModifier> =
    filterIsInstance<JsModifier.Background>().mapNotNull { it.shape }.map { JsModifier.Clip(it) }

@Composable
fun JsModifier.toComposeModifier(): Modifier = when (this) {
    is JsModifier.Margin -> toMarginModifier()
    is JsModifier.Padding -> toPaddingModifier()
    is JsModifier.Background -> toBackgroundModifier()
    is JsModifier.Border -> toBorderModifier()
    is JsModifier.Size -> toSizeModifier()
    is JsModifier.FillMaxWidth -> Modifier.fillMaxWidth(fraction)
    is JsModifier.FillMaxHeight -> Modifier.fillMaxHeight(fraction)
    is JsModifier.Clip -> Modifier.clip(shape.toComposeShape())
    is JsModifier.Opacity -> Modifier.alpha(alpha / OPAQUE)
    is JsModifier.BlendingMode -> Modifier.blendedWith(mode.toComposeBlendMode())
}

private const val OPAQUE = 255f

// Compose has no blend-mode modifier; the node is drawn into its own layer composited with the mode.
private fun Modifier.blendedWith(blendMode: BlendMode): Modifier = drawWithContent {
    drawIntoCanvas { canvas ->
        canvas.saveLayer(size.toRect(), Paint().apply { this.blendMode = blendMode })
        drawContent()
        canvas.restore()
    }
}

private fun JsBlendingMode.toComposeBlendMode(): BlendMode = when (this) {
    JsBlendingMode.NORMAL -> BlendMode.SrcOver
    JsBlendingMode.MULTIPLY -> BlendMode.Multiply
    JsBlendingMode.SCREEN -> BlendMode.Screen
    JsBlendingMode.OVERLAY -> BlendMode.Overlay
    JsBlendingMode.DARKEN -> BlendMode.Darken
    JsBlendingMode.LIGHTEN -> BlendMode.Lighten
    JsBlendingMode.COLOR_DODGE -> BlendMode.ColorDodge
    JsBlendingMode.COLOR_BURN -> BlendMode.ColorBurn
    JsBlendingMode.HARD_LIGHT -> BlendMode.Hardlight
    JsBlendingMode.SOFT_LIGHT -> BlendMode.Softlight
    JsBlendingMode.DIFFERENCE -> BlendMode.Difference
    JsBlendingMode.EXCLUSION -> BlendMode.Exclusion
    JsBlendingMode.HUE -> BlendMode.Hue
    JsBlendingMode.SATURATION -> BlendMode.Saturation
    JsBlendingMode.COLOR -> BlendMode.Color
    JsBlendingMode.LUMINOSITY -> BlendMode.Luminosity
}

@Composable
private fun JsModifier.Margin.toMarginModifier(): Modifier {
    // Margin is converted to padding (applied before background in modifier chain)
    val allMargin = all
    val horizontalMargin = horizontal
    val verticalMargin = vertical
    return when {
        allMargin != null -> Modifier.padding(allMargin.dp)
        horizontalMargin != null || verticalMargin != null -> Modifier.padding(
            horizontal = (horizontalMargin ?: 0).dp,
            vertical = (verticalMargin ?: 0).dp
        )
        else -> Modifier.padding(
            start = (start ?: 0).dp,
            top = (top ?: 0).dp,
            end = (end ?: 0).dp,
            bottom = (bottom ?: 0).dp
        )
    }
}

@Composable
private fun JsModifier.Padding.toPaddingModifier(): Modifier {
    val allPadding = all
    val horizontalPadding = horizontal
    val verticalPadding = vertical
    return when {
        allPadding != null -> Modifier.padding(allPadding.dp)
        horizontalPadding != null || verticalPadding != null -> Modifier.padding(
            horizontal = (horizontalPadding ?: 0).dp,
            vertical = (verticalPadding ?: 0).dp
        )
        else -> Modifier.padding(
            start = (start ?: 0).dp,
            top = (top ?: 0).dp,
            end = (end ?: 0).dp,
            bottom = (bottom ?: 0).dp
        )
    }
}

@Composable
private fun JsModifier.Background.toBackgroundModifier(): Modifier {
    val bgColor = color.toComposeColor()
    val bgShape = shape
    return if (bgShape != null) {
        Modifier.background(bgColor, bgShape.toComposeShape())
    } else {
        Modifier.background(bgColor)
    }
}

@Composable
private fun JsModifier.Border.toBorderModifier(): Modifier {
    val borderColor = color.toComposeColor()
    val borderShape = shape?.toComposeShape() ?: PolkadotTheme.shapes.zero
    return Modifier.border(width.dp, borderColor, borderShape)
}

private fun JsModifier.Size.toSizeModifier(): Modifier {
    var modifier: Modifier = Modifier
    width?.let { modifier = modifier.width(it.dp) }
    height?.let { modifier = modifier.height(it.dp) }
    minWidth?.let { modifier = modifier.widthIn(min = it.dp) }
    maxWidth?.let { modifier = modifier.widthIn(max = it.dp) }
    minHeight?.let { modifier = modifier.heightIn(min = it.dp) }
    maxHeight?.let { modifier = modifier.heightIn(max = it.dp) }
    return modifier
}

@Composable
fun JsShape.toComposeShape(): Shape = when (this) {
    is JsShape.Circle -> PolkadotTheme.shapes.full
    is JsShape.Square -> RectangleShape
    is JsShape.Rounded -> {
        if (topStart != null || topEnd != null || bottomStart != null || bottomEnd != null) {
            RoundedCornerShape(
                topStart = (topStart ?: radius).dp,
                topEnd = (topEnd ?: radius).dp,
                bottomStart = (bottomStart ?: radius).dp,
                bottomEnd = (bottomEnd ?: radius).dp
            )
        } else {
            RoundedCornerShape(radius.dp)
        }
    }
}

@Composable
fun JsColor.toComposeColor(): Color = when (this) {
    JsColor.BG_SURFACE_MAIN -> PolkadotTheme.colors.bg.surface.main
    JsColor.BG_SURFACE_CONTAINER -> PolkadotTheme.colors.bg.surface.container
    JsColor.BG_SURFACE_NESTED -> PolkadotTheme.colors.bg.surface.nested
    JsColor.FG_PRIMARY -> PolkadotTheme.colors.fg.primary
    JsColor.FG_SECONDARY -> PolkadotTheme.colors.fg.secondary
    JsColor.FG_TERTIARY -> PolkadotTheme.colors.fg.tertiary
    JsColor.FG_ERROR -> PolkadotTheme.colors.fg.error
    JsColor.FG_SUCCESS -> PolkadotTheme.colors.fg.success
    JsColor.FG_WARNING -> PolkadotTheme.colors.fg.warning
    JsColor.FG_STATIC_WHITE -> PolkadotTheme.colors.fg.staticWhite
}
