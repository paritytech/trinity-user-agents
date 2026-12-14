package io.paritytech.polkadotapp.feature_backup_impl.presentation.common

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.TopBarTitleAlignment
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

private val TEXTS_MAX_WIDTH = 300.dp

@Composable
fun WalletSetupScaffold(
    title: String,
    onBackClick: () -> Unit,
    verticalArrangement: Arrangement.Vertical,
    content: @Composable ColumnScope.() -> Unit,
) {
    PolkadotSurface(modifier = Modifier.fillMaxSize()) {
        Column(modifier = Modifier.fillMaxSize().systemBarsPadding()) {
            PolkadotTopBar(
                navigationAction = rememberTopBarAction(onBackClick),
                title = title,
                titleAlignment = TopBarTitleAlignment.Center
            )

            WalletSetupBody(verticalArrangement = verticalArrangement, content = content)
        }
    }
}

// The scroll column measures with an unbounded height, so it takes the viewport as its minimum height
// to let a centred arrangement centre the content on screen.
@Composable
private fun ColumnScope.WalletSetupBody(
    verticalArrangement: Arrangement.Vertical,
    content: @Composable ColumnScope.() -> Unit,
) {
    BoxWithConstraints(modifier = Modifier.weight(1f).fillMaxWidth()) {
        Column(
            modifier = Modifier
                .verticalScroll(rememberScrollState())
                .heightIn(min = maxHeight)
                .fillMaxWidth()
                .padding(
                    start = PolkadotTheme.spacings.mediumIncreased,
                    end = PolkadotTheme.spacings.mediumIncreased,
                    top = PolkadotTheme.spacings.large,
                    bottom = PolkadotTheme.spacings.extraLargeIncreased
                ),
            verticalArrangement = verticalArrangement,
            horizontalAlignment = Alignment.CenterHorizontally,
            content = content
        )
    }
}

@Composable
fun WalletSetupTexts(title: String, description: String) {
    Column(
        modifier = Modifier.widthIn(max = TEXTS_MAX_WIDTH),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small)
    ) {
        NovaText(
            text = title,
            style = PolkadotTheme.typography.headline.small,
            color = PolkadotTheme.colors.fg.primary,
            textAlign = TextAlign.Center
        )

        NovaText(
            text = description,
            style = PolkadotTheme.typography.paragraph.large,
            color = PolkadotTheme.colors.fg.secondary,
            textAlign = TextAlign.Center
        )
    }
}

@Composable
fun WalletSetupPrimaryButton(text: String, enabled: Boolean, loading: Boolean, onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = text,
        style = PolkadotButtonStyle.primary(),
        enabled = enabled && !loading,
        loading = loading,
        onClick = onClick
    )
}

@Composable
fun WalletSetupSecondaryButton(text: String, enabled: Boolean, onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = text,
        style = PolkadotButtonStyle.secondary(),
        enabled = enabled,
        onClick = onClick
    )
}
