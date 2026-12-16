@file:OptIn(ExperimentalMaterial3Api::class)

package io.paritytech.polkadotapp.feature_app_update_impl.presentation.recommended

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdateMethod
import io.paritytech.polkadotapp.common.R as RCommon

/** What the recommended update sheet says, which depends on what its button still has to do. */
enum class RecommendedUpdateCopy(
    @param:StringRes val title: Int,
    @param:StringRes val message: Int,
    @param:StringRes val action: Int,
) {
    /** The button leads to where the newer build can be fetched. */
    Available(
        title = RCommon.string.app_update_available_title,
        message = RCommon.string.app_update_available_message,
        action = RCommon.string.app_update_action,
    ),

    /** Google Play holds the downloaded build, and the button relaunches the app into it. */
    Downloaded(
        title = RCommon.string.app_update_downloaded_title,
        message = RCommon.string.app_update_downloaded_message,
        action = RCommon.string.app_update_relaunch_action,
    );

    companion object {
        fun of(method: AppUpdateMethod) = when (method) {
            AppUpdateMethod.GooglePlay -> Downloaded
            is AppUpdateMethod.Link -> Available
        }
    }
}

@Composable
fun RecommendedUpdateOverlay(
    isVisible: Boolean,
    copy: RecommendedUpdateCopy?,
    onUpdateClick: (() -> Unit)?,
    onLaterClick: () -> Unit,
) {
    // The sheet slides away after its prompt is gone, and keeps saying what it said.
    var shownCopy by remember { mutableStateOf(copy) }
    if (copy != null) shownCopy = copy

    PolkadotTheme {
        NovaModalBottomSheet(
            isVisible = isVisible,
            onDismissRequest = onLaterClick,
        ) {
            shownCopy?.let {
                RecommendedUpdateContent(
                    copy = it,
                    onUpdateClick = onUpdateClick,
                    onLaterClick = onLaterClick,
                )
            }
        }
    }
}

@Composable
private fun RecommendedUpdateContent(
    copy: RecommendedUpdateCopy,
    onUpdateClick: (() -> Unit)?,
    onLaterClick: () -> Unit,
) {
    Column(
        modifier = Modifier.padding(
            horizontal = PolkadotTheme.spacings.mediumIncreased,
            vertical = PolkadotTheme.spacings.large,
        ),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        NovaText(
            text = stringResource(copy.title),
            style = PolkadotTheme.typography.headline.small,
            textAlign = TextAlign.Center,
        )

        VerticalSpacer { mediumIncreased }

        NovaText(
            text = stringResource(copy.message),
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.secondary,
            textAlign = TextAlign.Center,
        )

        VerticalSpacer { extraLarge }

        if (onUpdateClick != null) {
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(copy.action),
                style = PolkadotButtonStyle.primary(),
                onClick = onUpdateClick,
            )

            VerticalSpacer { small }
        }

        PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = stringResource(RCommon.string.app_update_later),
            style = PolkadotButtonStyle.ghost(),
            onClick = onLaterClick,
        )
    }
}

@Preview
@Composable
private fun RecommendedUpdateOverlayPreview() {
    RecommendedUpdateOverlay(
        isVisible = true,
        copy = RecommendedUpdateCopy.Available,
        onUpdateClick = {},
        onLaterClick = {},
    )
}
