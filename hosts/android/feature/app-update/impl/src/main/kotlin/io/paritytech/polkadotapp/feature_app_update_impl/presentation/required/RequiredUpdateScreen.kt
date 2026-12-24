package io.paritytech.polkadotapp.feature_app_update_impl.presentation.required

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.empty.EmptyScreenState
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Download
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun RequiredUpdateScreen(
    updateUrl: String?,
    onUpdateClick: (String) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(PolkadotTheme.colors.bg.surface.main)
            .systemBarsPadding()
            .padding(
                horizontal = PolkadotTheme.spacings.mediumIncreased,
                vertical = PolkadotTheme.spacings.large,
            ),
    ) {
        EmptyScreenState(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            illustration = rememberVectorPainter(NovaIcons.Download),
            title = stringResource(RCommon.string.app_update_required_title),
            message = stringResource(RCommon.string.app_update_required_message),
        )

        if (updateUrl != null) {
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(RCommon.string.app_update_action),
                style = PolkadotButtonStyle.primary(),
                onClick = { onUpdateClick(updateUrl) },
            )
        }
    }
}

@Preview
@Composable
private fun RequiredUpdateScreenPreview() {
    PolkadotTheme {
        RequiredUpdateScreen(updateUrl = "https://example.com", onUpdateClick = {})
    }
}
