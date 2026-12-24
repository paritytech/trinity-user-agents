package io.paritytech.polkadotapp.feature_backup_impl.presentation.common

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.common.R as RCommon

enum class PasskeyRetryAction {
    TRY_AGAIN,
    SET_SCREEN_LOCK,
}

@Composable
internal fun PasskeyRetryAction.text(): String {
    val textRes = when (this) {
        PasskeyRetryAction.TRY_AGAIN -> RCommon.string.passkey_try_again_action
        PasskeyRetryAction.SET_SCREEN_LOCK -> RCommon.string.passkey_set_screen_lock_action
    }

    return stringResource(textRes)
}
