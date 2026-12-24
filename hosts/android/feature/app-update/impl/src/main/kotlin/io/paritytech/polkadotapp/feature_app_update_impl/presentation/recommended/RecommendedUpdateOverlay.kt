@file:OptIn(ExperimentalMaterial3Api::class)

package io.paritytech.polkadotapp.feature_app_update_impl.presentation.recommended

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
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
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun RecommendedUpdateOverlay(
    isVisible: Boolean,
    updateUrl: String?,
    onUpdateClick: (String) -> Unit,
    onLaterClick: () -> Unit,
) {
    PolkadotTheme {
        NovaModalBottomSheet(
            isVisible = isVisible,
            onDismissRequest = onLaterClick,
        ) {
            RecommendedUpdateContent(
                updateUrl = updateUrl,
                onUpdateClick = onUpdateClick,
                onLaterClick = onLaterClick,
            )
        }
    }
}

@Composable
private fun RecommendedUpdateContent(
    updateUrl: String?,
    onUpdateClick: (String) -> Unit,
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
            text = stringResource(RCommon.string.app_update_available_title),
            style = PolkadotTheme.typography.headline.small,
            textAlign = TextAlign.Center,
        )

        VerticalSpacer { mediumIncreased }

        NovaText(
            text = stringResource(RCommon.string.app_update_available_message),
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.secondary,
            textAlign = TextAlign.Center,
        )

        VerticalSpacer { extraLarge }

        if (updateUrl != null) {
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(RCommon.string.app_update_action),
                style = PolkadotButtonStyle.primary(),
                onClick = { onUpdateClick(updateUrl) },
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
        updateUrl = "https://example.com",
        onUpdateClick = {},
        onLaterClick = {},
    )
}
