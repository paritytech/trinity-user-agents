package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.compose

import androidx.activity.compose.BackHandler
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.utils.KeepScreenOn
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferConfirmationSheetContent
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.DeviceTransferSenderContract
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.compose.components.DeviceTransferSenderContent
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderStep
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceTransferSenderScreen(contract: DeviceTransferSenderContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    BackHandler(onBack = contract::onBackClick)

    if (state.step != DeviceTransferSenderStep.CancelledOnNewPhone) {
        KeepScreenOn()
    }

    DeviceTransferSenderContent(
        state = state,
        onCancelClick = contract::onCancelClick,
        onBackToChatsClick = contract::onBackToChatsClick,
    )

    NovaModalBottomSheet(
        isVisible = state.isCancelConfirmationVisible,
        onDismissRequest = contract::onCancelConfirmationDismissed,
    ) {
        DeviceTransferConfirmationSheetContent(
            title = stringResource(RCommon.string.device_transfer_cancel_title),
            message = stringResource(RCommon.string.device_transfer_cancel_sender_body),
            points = persistentListOf(),
            confirmText = stringResource(RCommon.string.device_transfer_receiver_action_cancel_transfer),
            dismissText = stringResource(RCommon.string.device_transfer_cancel_keep),
            isConfirming = false,
            stallReport = {},
            onConfirm = contract::onCancelTransferConfirmed,
            onDismiss = contract::onCancelConfirmationDismissed,
        )
    }
}
