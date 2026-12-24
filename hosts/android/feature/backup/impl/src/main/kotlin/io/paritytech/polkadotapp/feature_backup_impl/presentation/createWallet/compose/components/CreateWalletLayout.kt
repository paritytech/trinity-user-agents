package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.WalletSetupScaffold
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun CreateWalletScaffold(onBackClick: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    WalletSetupScaffold(
        title = stringResource(RCommon.string.create_wallet_toolbar_title),
        onBackClick = onBackClick,
        verticalArrangement = Arrangement.Center,
        content = content
    )
}

// Buttons take the width of the widest one, so the pill above a long text button matches its width.
@Composable
fun CreateWalletHugButtons(content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier.width(IntrinsicSize.Max),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
        content = content
    )
}

@Composable
fun UsePhraseTextButton(onUsePhrase: () -> Unit) {
    PolkadotTextButton(
        text = stringResource(RCommon.string.create_wallet_use_phrase_action),
        style = PolkadotButtonStyle.ghost(),
        onClick = onUsePhrase
    )
}
