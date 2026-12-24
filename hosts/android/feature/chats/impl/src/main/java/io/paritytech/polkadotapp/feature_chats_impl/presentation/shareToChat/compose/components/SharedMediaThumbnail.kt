package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.compose.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.CheckCircleFilled
import io.paritytech.polkadotapp.design.components.icon.vectors.VideoPlay
import io.paritytech.polkadotapp.design.components.icon.vectors.WarningFilled
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components.messages.multimedia.ImagePreview
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.SharedMediaStatus
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.SharedMediaUiModel
import io.paritytech.polkadotapp.common.R as RCommon

private val SharedMediaThumbnailSize = 72.dp
private val StatusIconSize = 24.dp
private val ProgressSize = 24.dp

@Composable
internal fun SharedMediaThumbnail(media: SharedMediaUiModel) {
    PolkadotSurface(
        modifier = Modifier.size(SharedMediaThumbnailSize),
        shape = PolkadotTheme.shapes.large,
        color = PolkadotTheme.colors.bg.surface.nested,
    ) {
        Box(modifier = Modifier.fillMaxSize()) {
            ImagePreview(
                modifier = Modifier.fillMaxSize(),
                uri = media.previewUri,
                blurHash = null,
            )

            if (media.isVideo) {
                NovaIcon(
                    modifier = Modifier
                        .align(Alignment.Center)
                        .size(StatusIconSize),
                    imageVector = NovaIcons.VideoPlay,
                    contentDescription = stringResource(RCommon.string.chat_attachment_name_video),
                    tint = PolkadotTheme.colors.fg.staticWhite,
                )
            }

            SharedMediaStatusOverlay(status = media.status)
        }
    }
}

@Composable
private fun SharedMediaStatusOverlay(status: SharedMediaStatus) {
    when (status) {
        SharedMediaStatus.READY -> Unit

        SharedMediaStatus.PREPARING,
        SharedMediaStatus.SENDING -> StatusScrim {
            NovaCircularProgressIndicator(
                modifier = Modifier.size(ProgressSize),
                strokeWidth = 2.dp,
            )
        }

        SharedMediaStatus.SENT -> StatusScrim {
            NovaIcon(
                modifier = Modifier.size(StatusIconSize),
                imageVector = NovaIcons.CheckCircleFilled,
                contentDescription = stringResource(RCommon.string.share_to_chat_media_sent),
                tint = PolkadotTheme.colors.fg.success,
            )
        }

        SharedMediaStatus.FAILED,
        SharedMediaStatus.REJECTED -> StatusScrim {
            NovaIcon(
                modifier = Modifier.size(StatusIconSize),
                imageVector = NovaIcons.WarningFilled,
                contentDescription = stringResource(RCommon.string.share_to_chat_media_not_sent),
                tint = PolkadotTheme.colors.fg.error,
            )
        }
    }
}

@Composable
private fun StatusScrim(content: @Composable () -> Unit) {
    PolkadotSurface(
        modifier = Modifier.fillMaxSize(),
        color = PolkadotTheme.colors.bg.surface.overlay,
    ) {
        // The surface stretches its direct child to its own size, so the box keeps the icon at its size.
        Box(contentAlignment = Alignment.Center) {
            content()
        }
    }
}
