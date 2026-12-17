package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarCircleButton
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarPill
import io.paritytech.polkadotapp.design.components.avatar.PolkadotAvatar
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowLeft
import io.paritytech.polkadotapp.design.components.icon.vectors.CallFilled
import io.paritytech.polkadotapp.design.components.icon.vectors.More
import io.paritytech.polkadotapp.design.components.icon.vectors.ShieldBroken
import io.paritytech.polkadotapp.design.components.icon.vectors.VideocamFilled
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatDisplayUiModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatToolbarAction
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun ChatFeedToolbar(
    displayState: LoadingState<ChatDisplayUiModel>,
    toolbarActions: ImmutableList<ChatToolbarAction>,
    showAvatar: Boolean,
    showPrivacyWarning: Boolean,
    onBack: () -> Unit,
    onStartCallClick: (withVideo: Boolean) -> Unit,
    onMenuClick: () -> Unit,
    onPrivacyWarningClick: () -> Unit,
) {
    val isLoaded = displayState is LoadingState.Loaded
    val displayData = displayState.dataOrNull
    val avatarModel = displayData?.avatarModel?.takeIf { showAvatar }

    val leadingAvatar: (@Composable () -> Unit)? = if (avatarModel != null) {
        { PolkadotAvatar(model = avatarModel, modifier = Modifier.size(IdBarMetrics.IconCircle)) }
    } else {
        null
    }

    val resolvedActions: ImmutableList<ChatToolbarAction> = if (isLoaded) toolbarActions else persistentListOf()
    val screenWidth = LocalWindowInfo.current.containerDpSize.width

    Row(
        horizontalArrangement = Arrangement.spacedBy(IdBarMetrics.Gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IdBarCircleButton(
            icon = NovaIcons.ArrowLeft,
            contentDescription = stringResource(RCommon.string.common_back),
            onClick = onBack,
        )

        displayData?.let {
            IdBarPill(
                modifier = Modifier.widthIn(
                    max = IdBarMetrics.pillMaxWidth(screenWidth, trailingButtons = resolvedActions.size, hasBack = true)
                ),
                title = it.username,
                contentDescription = it.username,
                onClick = null,
                leading = leadingAvatar,
                trailing = privacyWarningContent(showPrivacyWarning, onPrivacyWarningClick),
            )
        }

        resolvedActions.forEach { action ->
            key(action) {
                when (action) {
                    ChatToolbarAction.VIDEO_CALL -> IdBarCircleButton(
                        icon = NovaIcons.VideocamFilled,
                        contentDescription = stringResource(RCommon.string.id_bar_video_call),
                        onClick = { onStartCallClick(true) },
                    )
                    ChatToolbarAction.AUDIO_CALL -> IdBarCircleButton(
                        icon = NovaIcons.CallFilled,
                        contentDescription = stringResource(RCommon.string.id_bar_call),
                        onClick = { onStartCallClick(false) },
                    )
                    ChatToolbarAction.MENU -> IdBarCircleButton(
                        icon = NovaIcons.More,
                        contentDescription = stringResource(RCommon.string.id_bar_more),
                        onClick = onMenuClick,
                    )
                }
            }
        }
    }
}

private fun privacyWarningContent(isVisible: Boolean, onClick: () -> Unit): (@Composable () -> Unit)? {
    if (!isVisible) return null

    return { PrivacyWarningIcon(onClick) }
}

@Composable
private fun PrivacyWarningIcon(onClick: () -> Unit) {
    NovaIcon(
        modifier = Modifier
            .size(20.dp)
            .clickable(onClick = onClick),
        imageVector = NovaIcons.ShieldBroken,
        tint = PolkadotTheme.colors.fg.warning,
    )
}
