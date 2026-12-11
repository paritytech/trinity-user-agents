package io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.recover.RecoverOptionsTestTags
import io.paritytech.polkadotapp.feature_backup_impl.recover.model.RecoverOptionsUiState
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun RecoverOptionsList(
    state: RecoverOptionsUiState.Options,
    onRestoreFromPasskey: () -> Unit,
    onImportRecoveryPhrase: () -> Unit,
    onClose: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(vertical = PolkadotTheme.spacings.large, horizontal = PolkadotTheme.spacings.mediumIncreased)
    ) {
        if (state.isPasskeyRestoreAvailable) {
            PasskeyRestoreOption(onClick = onRestoreFromPasskey)

            VerticalSpacer { small }
        }

        ImportPhraseOption(onClick = onImportRecoveryPhrase)

        VerticalSpacer { mediumIncreased }

        CloseButton(onClick = onClose)
    }
}

@Composable
private fun PasskeyRestoreOption(onClick: () -> Unit) {
    OptionButton(
        title = stringResource(RCommon.string.create_or_recover_options_recover_passkey_action_title),
        description = stringResource(RCommon.string.create_or_recover_options_recover_passkey_action_description),
        onAction = onClick
    )
}

@Composable
private fun ImportPhraseOption(onClick: () -> Unit) {
    OptionButton(
        modifier = Modifier.testTag(RecoverOptionsTestTags.IMPORT_RECOVERY_PHRASE),
        title = stringResource(RCommon.string.create_or_recover_options_recover_phrase_action_title),
        description = stringResource(RCommon.string.create_or_recover_options_recover_phrase_action_description),
        onAction = onClick
    )
}

@Composable
private fun CloseButton(onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(RCommon.string.common_close),
        style = PolkadotButtonStyle.ghost(),
        enabled = true,
        onClick = onClick
    )
}
