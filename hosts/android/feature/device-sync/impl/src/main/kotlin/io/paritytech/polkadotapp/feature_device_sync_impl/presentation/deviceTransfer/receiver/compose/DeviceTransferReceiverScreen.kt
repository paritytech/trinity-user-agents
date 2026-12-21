package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.compose

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.dialog.NovaAlertDialog
import io.paritytech.polkadotapp.design.utils.KeepScreenOn
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferConfirmationSheetContent
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.DeviceTransferReceiverContract
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.compose.components.DeviceTransferReceiverContent
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferActivationState
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverSheet
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverStep
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceTransferReceiverScreen(contract: DeviceTransferReceiverContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    BackHandler(onBack = contract::onBackClick)

    if (state.step.keepsScreenOn()) {
        KeepScreenOn()
    }

    DeviceTransferReceiverContent(
        state = state,
        onTransferClick = contract::onTransferClick,
        onCancelClick = contract::onCancelClick,
        onNoAccessClick = contract::onNoAccessClick,
        onMakeThisPhoneActiveClick = contract::onMakeThisPhoneActiveClick,
        onContinueClick = contract::onContinueClick,
    )

    NovaModalBottomSheet(
        isVisible = state.sheet == DeviceTransferReceiverSheet.CANCEL_TRANSFER,
        onDismissRequest = contract::onSheetDismissed,
    ) {
        DeviceTransferConfirmationSheetContent(
            title = stringResource(RCommon.string.device_transfer_cancel_title),
            message = stringResource(RCommon.string.device_transfer_cancel_body),
            points = persistentListOf(),
            confirmText = stringResource(RCommon.string.device_transfer_receiver_action_cancel_transfer),
            dismissText = stringResource(RCommon.string.device_transfer_cancel_keep),
            isConfirming = false,
            stallReport = {},
            onConfirm = contract::onCancelTransferConfirmed,
            onDismiss = contract::onSheetDismissed,
        )
    }

    NovaModalBottomSheet(
        isVisible = state.sheet == DeviceTransferReceiverSheet.ACTIVATE_WITHOUT_TRANSFER,
        onDismissRequest = contract::onSheetDismissed,
    ) {
        DeviceTransferConfirmationSheetContent(
            title = stringResource(RCommon.string.device_transfer_activate_title),
            message = stringResource(RCommon.string.device_transfer_activate_body),
            points = persistentListOf(
                stringResource(RCommon.string.device_transfer_activate_point_data),
                stringResource(RCommon.string.device_transfer_activate_point_old_phone),
                stringResource(RCommon.string.device_transfer_activate_point_later),
            ),
            confirmText = stringResource(RCommon.string.device_transfer_activate_action),
            dismissText = stringResource(RCommon.string.common_cancel),
            isConfirming = state.activation == DeviceTransferActivationState.IN_PROGRESS,
            stallReport = { contract.stalenessReport.DisplayReport(Modifier.fillMaxWidth()) },
            onConfirm = contract::onActivationConfirmed,
            onDismiss = contract::onSheetDismissed,
        )
    }

    NovaModalBottomSheet(
        isVisible = state.sheet == DeviceTransferReceiverSheet.ACTIVATE_WITH_UNKNOWN_ACTIVE_PHONE,
        onDismissRequest = contract::onSheetDismissed,
    ) {
        DeviceTransferConfirmationSheetContent(
            title = stringResource(RCommon.string.device_transfer_make_active_title),
            message = stringResource(RCommon.string.device_transfer_make_active_body),
            points = persistentListOf(
                stringResource(RCommon.string.device_transfer_activate_point_data),
                stringResource(RCommon.string.device_transfer_activate_point_old_phone),
                stringResource(RCommon.string.device_transfer_activate_point_later),
            ),
            confirmText = stringResource(RCommon.string.device_transfer_make_active_action),
            dismissText = stringResource(RCommon.string.common_cancel),
            isConfirming = state.activation == DeviceTransferActivationState.IN_PROGRESS,
            stallReport = { contract.stalenessReport.DisplayReport(Modifier.fillMaxWidth()) },
            onConfirm = contract::onActivationConfirmed,
            onDismiss = contract::onSheetDismissed,
        )
    }

    if (state.activation == DeviceTransferActivationState.FAILED) {
        NovaAlertDialog(
            title = stringResource(RCommon.string.common_error_general_title),
            text = stringResource(RCommon.string.device_transfer_activation_failed),
            positiveButtonTitle = stringResource(RCommon.string.common_close),
            onPositiveButtonClick = contract::onActivationErrorDismissed,
            onDismissRequest = contract::onActivationErrorDismissed,
        )
    }
}

private fun DeviceTransferReceiverStep.keepsScreenOn(): Boolean = when (this) {
    DeviceTransferReceiverStep.Waiting,
    DeviceTransferReceiverStep.Connecting,
    is DeviceTransferReceiverStep.Transferring,
    is DeviceTransferReceiverStep.Reconnecting,
    DeviceTransferReceiverStep.Finishing -> true

    else -> false
}
