package io.paritytech.polkadotapp.common.presentation.statusBar

import android.animation.ValueAnimator
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import io.paritytech.polkadotapp.design.components.docklet.DockletMaterials
import io.paritytech.polkadotapp.design.components.docklet.DockletMoment
import io.paritytech.polkadotapp.design.components.docklet.LocalDockletPalette
import io.paritytech.polkadotapp.design.components.docklet.dockletBackdrop
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletHaptics
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.idBar.IdBarMotion
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

@Composable
fun IdBarPill(
    modifier: Modifier = Modifier,
    title: String,
    contentDescription: String,
    onClick: (() -> Unit)?,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    highlighted: Boolean = false,
) {
    IdBarGlass(
        modifier = modifier,
        contentDescription = contentDescription,
        onClick = onClick,
        highlighted = highlighted,
    ) {
        Row(
            modifier = Modifier
                .height(IdBarMetrics.ControlSize)
                .padding(
                    start = if (leading != null) PolkadotTheme.spacings.tiny else PolkadotTheme.spacings.mediumIncreased,
                    end = PolkadotTheme.spacings.mediumIncreased,
                ),
            horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (leading != null) {
                Row(modifier = Modifier.clearAndSetSemantics {}) { leading() }
            }

            NovaText(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .clearAndSetSemantics {},
                text = title,
                style = PolkadotTheme.typography.title.small,
                color = PolkadotTheme.colors.fg.primary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            trailing?.invoke()
        }
    }
}

@Composable
internal fun IdBarGlass(
    modifier: Modifier,
    contentDescription: String,
    onClick: (() -> Unit)?,
    highlighted: Boolean,
    content: @Composable BoxScope.() -> Unit,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val active = pressed || highlighted
    val animationsEnabled = remember(active) { ValueAnimator.areAnimatorsEnabled() }
    val swellProgress by animateFloatAsState(
        targetValue = if (active) 1f else 0f,
        animationSpec = IdBarMotion.spring(),
        label = "idBarGlassSwell",
    )
    val haptics = rememberDockletHaptics()
    LaunchedEffect(pressed) {
        if (pressed) haptics.perform(DockletMoment.SlotTap)
    }

    val palette = LocalDockletPalette.current
    val shape = CircleShape
    val swell = IdBarMotion.pressSwell(animationsEnabled)

    Box(modifier = modifier) {
        PolkadotSurface(
            modifier = Modifier
                .graphicsLayer {
                    val grow = swell.toPx() * 2 * swellProgress
                    if (size.width > 0f && size.height > 0f) {
                        scaleX = (size.width + grow) / size.width
                        scaleY = (size.height + grow) / size.height
                    }
                }
                .drawWithCache {
                    val brightened = Paint().apply {
                        val scale = IdBarMotion.PRESS_BRIGHTNESS
                        colorFilter = ColorFilter.colorMatrix(ColorMatrix().apply { setToScale(scale, scale, scale, 1f) })
                    }
                    val bounds = Rect(0f, 0f, size.width, size.height)
                    onDrawWithContent {
                        if (active) {
                            drawIntoCanvas { canvas ->
                                canvas.saveLayer(bounds, brightened)
                                drawContent()
                                canvas.restore()
                            }
                        } else {
                            drawContent()
                        }
                    }
                }
                .dockletBackdrop(LocalIdBarPlateBackground.current.backdrop, shape) { DockletMaterials.PillBlurSigma }
                .semantics {
                    this.contentDescription = contentDescription
                    if (onClick != null) role = Role.Button
                },
            shape = shape,
            color = palette.glassFill,
            border = BorderStroke(PolkadotTheme.borders.default, palette.glassStroke),
            contentAlignment = Alignment.Center,
            interactionSource = interactionSource,
            onClick = onClick,
            content = content,
        )
    }
}
