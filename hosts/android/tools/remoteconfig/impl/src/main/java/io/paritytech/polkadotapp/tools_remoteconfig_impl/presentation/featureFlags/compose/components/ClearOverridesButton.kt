package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.compose.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.dialog.NovaAlertDialog
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun ClearOverridesButton(count: Int, onConfirmed: () -> Unit) {
    var confirming by remember { mutableStateOf(false) }
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(RCommon.string.feature_flags_clear_overrides, count),
        style = PolkadotButtonStyle.secondary(),
        onClick = { confirming = true },
    )
    if (confirming) {
        NovaAlertDialog(
            title = pluralStringResource(RCommon.plurals.feature_flags_confirm_clear, count, count),
            text = stringResource(RCommon.string.feature_flags_clear_message),
            positiveButtonTitle = stringResource(RCommon.string.common_clear),
            onPositiveButtonClick = {
                confirming = false
                onConfirmed()
            },
            negativeButtonTitle = stringResource(RCommon.string.common_cancel),
            onNegativeButtonClick = { confirming = false },
            onDismissRequest = { confirming = false },
        )
    }
}
