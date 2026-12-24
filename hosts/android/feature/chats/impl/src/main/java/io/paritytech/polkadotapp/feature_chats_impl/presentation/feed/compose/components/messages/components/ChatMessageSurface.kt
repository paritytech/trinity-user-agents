package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components.messages.components

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.common.utils.longPressIgnoreChildren
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageGrouping
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageSurfaceStyle
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.MessageLayoutInfo

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChatMessageSurface(
    modifier: Modifier = Modifier,
    direction: ChatMessageUiModel.Direction,
    grouping: ChatMessageGrouping = ChatMessageGrouping.Standalone,
    style: ChatMessageSurfaceStyle = ChatMessageSurfaceStyle.default(direction),
    showBackground: Boolean = true,
    onLongPress: ((MessageLayoutInfo) -> Unit)? = null,
    content: @Composable BoxScope.() -> Unit
) {
    val shape = when {
        style == ChatMessageSurfaceStyle.Transparent -> PolkadotTheme.shapes.zero
        !grouping.isTopAttached && !grouping.isBottomAttached -> PolkadotTheme.shapes.mediumIncreased
        else -> chatBubbleCorners(direction = direction, grouping = grouping, style = style).toShape()
    }

    val coordinatesRef = rememberCoordinatesHolder()
    val currentOnLongPress by rememberUpdatedState(onLongPress)
    val haptics = LocalHapticFeedback.current

    val clickModifier = if (onLongPress != null) {
        Modifier
            .onGloballyPositioned { coordinatesRef.value = it }
            .pointerInput(Unit) {
                longPressIgnoreChildren {
                    val coords = coordinatesRef.value
                    if (coords != null && coords.isAttached) {
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        currentOnLongPress?.invoke(MessageLayoutInfo(coords.positionInWindow(), coords.size))
                    }
                }
            }
    } else {
        Modifier
    }

    PolkadotSurface(
        modifier = modifier
            .then(clickModifier)
            .alpha(style.alpha),
        shape = shape,
        color = if (showBackground) style.backgroundColor else Color.Transparent,
        border = style.border,
        content = content
    )
}

@Immutable
internal data class ChatBubbleCorners(
    val topStart: Dp,
    val topEnd: Dp,
    val bottomEnd: Dp,
    val bottomStart: Dp
) {
    fun toShape(scale: Float = 1f): Shape = RoundedCornerShape(
        topStart = topStart * scale,
        topEnd = topEnd * scale,
        bottomEnd = bottomEnd * scale,
        bottomStart = bottomStart * scale
    )
}

@Composable
internal fun chatBubbleCorners(
    direction: ChatMessageUiModel.Direction,
    grouping: ChatMessageGrouping,
    style: ChatMessageSurfaceStyle
): ChatBubbleCorners {
    val full = PolkadotTheme.radii.mediumIncreased
    val tail = PolkadotTheme.radii.small

    val topInside = if (grouping.isTopAttached) tail else full
    val bottomInside = if (grouping.isBottomAttached) tail else full

    return when {
        style == ChatMessageSurfaceStyle.Transparent -> ChatBubbleCorners(0.dp, 0.dp, 0.dp, 0.dp)
        direction == ChatMessageUiModel.Direction.INCOMING -> ChatBubbleCorners(
            topStart = topInside,
            topEnd = full,
            bottomEnd = full,
            bottomStart = bottomInside
        )
        else -> ChatBubbleCorners(
            topStart = full,
            topEnd = topInside,
            bottomEnd = bottomInside,
            bottomStart = full
        )
    }
}

// Holder for gesture-only layout data; avoid reading in composition to prevent recompositions.
private class CoordinatesHolder {
    var value: LayoutCoordinates? = null
}

@Composable
private fun rememberCoordinatesHolder(): CoordinatesHolder = remember { CoordinatesHolder() }
