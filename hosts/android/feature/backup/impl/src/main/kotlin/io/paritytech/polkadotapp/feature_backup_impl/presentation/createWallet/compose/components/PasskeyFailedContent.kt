package io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.compose.components

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.DottedAlert
import io.paritytech.polkadotapp.design.components.icon.vectors.DottedBlock
import io.paritytech.polkadotapp.design.components.icon.vectors.DottedCross
import io.paritytech.polkadotapp.design.components.icon.vectors.DottedLock
import io.paritytech.polkadotapp.feature_backup_impl.presentation.common.PasskeyRetryAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.CreateWalletUiState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailedAction
import io.paritytech.polkadotapp.feature_backup_impl.presentation.createWallet.model.PasskeyFailureReason
import io.paritytech.polkadotapp.common.R as RCommon

private class PasskeyFailureStatus(
    val illustration: ImageVector,
    @StringRes val titleRes: Int,
    @StringRes val descriptionRes: Int,
)

@Composable
fun PasskeyFailedContent(
    state: CreateWalletUiState.PasskeyFailed,
    onRetry: (PasskeyRetryAction) -> Unit,
    onOpenChrome: () -> Unit,
    onUsePhrase: () -> Unit,
    onBackClick: () -> Unit,
) {
    val failureStatus = state.reason.toFailureStatus()

    CreateWalletScaffold(onBackClick = onBackClick) {
        PasskeyHeader(
            illustration = failureStatus.illustration,
            isIllustrationPulsing = false,
            title = stringResource(failureStatus.titleRes),
            description = stringResource(failureStatus.descriptionRes)
        )

        PasskeyFailedButtons(
            mainAction = state.mainAction,
            onRetry = onRetry,
            onOpenChrome = onOpenChrome,
            onUsePhrase = onUsePhrase
        )
    }
}

@Composable
private fun PasskeyFailedButtons(
    mainAction: PasskeyFailedAction,
    onRetry: (PasskeyRetryAction) -> Unit,
    onOpenChrome: () -> Unit,
    onUsePhrase: () -> Unit,
) {
    when (mainAction) {
        is PasskeyFailedAction.Retry -> MainActionWithPhrase(
            text = mainAction.action.createWalletText(),
            onClick = { onRetry(mainAction.action) },
            onUsePhrase = onUsePhrase
        )
        PasskeyFailedAction.OpenChrome -> MainActionWithPhrase(
            text = stringResource(RCommon.string.create_wallet_open_chrome_action),
            onClick = onOpenChrome,
            onUsePhrase = onUsePhrase
        )
        PasskeyFailedAction.ContinueWithPhrase -> PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = stringResource(RCommon.string.create_wallet_use_phrase_action),
            onClick = onUsePhrase
        )
    }
}

@Composable
private fun MainActionWithPhrase(
    text: String,
    onClick: () -> Unit,
    onUsePhrase: () -> Unit,
) {
    CreateWalletHugButtons {
        PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = text,
            onClick = onClick
        )

        UsePhraseTextButton(onUsePhrase = onUsePhrase)
    }
}

private fun PasskeyFailureReason.toFailureStatus(): PasskeyFailureStatus = when (this) {
    PasskeyFailureReason.CANCELLED -> PasskeyFailureStatus(
        illustration = NovaIcons.DottedCross,
        titleRes = RCommon.string.create_wallet_cancelled_title,
        descriptionRes = RCommon.string.create_wallet_cancelled_description
    )
    PasskeyFailureReason.TRANSIENT -> PasskeyFailureStatus(
        illustration = NovaIcons.DottedAlert,
        titleRes = RCommon.string.create_wallet_transient_title,
        descriptionRes = RCommon.string.create_wallet_transient_description
    )
    PasskeyFailureReason.NO_SCREEN_LOCK -> PasskeyFailureStatus(
        illustration = NovaIcons.DottedLock,
        titleRes = RCommon.string.create_wallet_no_screen_lock_title,
        descriptionRes = RCommon.string.create_wallet_no_screen_lock_description
    )
    PasskeyFailureReason.PASSWORD_MANAGER_LOCKED -> PasskeyFailureStatus(
        illustration = NovaIcons.DottedLock,
        titleRes = RCommon.string.create_wallet_password_manager_locked_title,
        descriptionRes = RCommon.string.create_wallet_password_manager_locked_description
    )
    PasskeyFailureReason.UNAVAILABLE -> PasskeyFailureStatus(
        illustration = NovaIcons.DottedBlock,
        titleRes = RCommon.string.create_wallet_unavailable_title,
        descriptionRes = RCommon.string.create_wallet_unavailable_description
    )
}

@Composable
private fun PasskeyRetryAction.createWalletText(): String {
    val textRes = when (this) {
        PasskeyRetryAction.TRY_AGAIN -> RCommon.string.create_wallet_try_again_action
        PasskeyRetryAction.SET_SCREEN_LOCK -> RCommon.string.create_wallet_set_screen_lock_action
    }

    return stringResource(textRes)
}
