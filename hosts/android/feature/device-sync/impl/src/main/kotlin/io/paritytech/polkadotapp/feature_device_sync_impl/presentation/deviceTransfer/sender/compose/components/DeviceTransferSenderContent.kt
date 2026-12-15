package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.compose.components

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.AlertOutlined
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferDeviceCard
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferDoneRow
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferIllustration
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferProgressBar
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferScreenLayout
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferStatusIcon
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferWaitingRow
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.icons.WiFiOff
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderStep
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderUiState
import kotlin.math.roundToInt
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun DeviceTransferSenderContent(
    state: DeviceTransferSenderUiState,
    onCancelClick: () -> Unit,
    onBackToChatsClick: () -> Unit,
) {
    val step = state.step
    val newPhone = state.newPhone

    DeviceTransferScreenLayout(
        title = stringResource(step.titleRes()),
        message = step.messageRes()?.let { stringResource(it, newPhone.model) },
        header = { SenderHeader(step) },
        details = { SenderDetails(step, newPhone) },
        buttons = {
            when (step) {
                DeviceTransferSenderStep.Connecting ->
                    SenderButton(RCommon.string.common_cancel, PolkadotButtonStyle.ghost(), onCancelClick)

                is DeviceTransferSenderStep.SendingData,
                DeviceTransferSenderStep.SendingFiles,
                is DeviceTransferSenderStep.Reconnecting ->
                    SenderButton(RCommon.string.device_transfer_receiver_action_cancel_transfer, PolkadotButtonStyle.ghost(), onCancelClick)

                DeviceTransferSenderStep.Finishing -> Unit

                DeviceTransferSenderStep.CancelledOnNewPhone ->
                    SenderButton(RCommon.string.device_transfer_sender_action_back_to_chats, PolkadotButtonStyle.primary(), onBackToChatsClick)
            }
        },
    )
}

@Composable
private fun SenderHeader(step: DeviceTransferSenderStep) {
    when (step) {
        is DeviceTransferSenderStep.Reconnecting ->
            DeviceTransferStatusIcon(imageVector = WiFiOff, tint = PolkadotTheme.colors.fg.warning)

        DeviceTransferSenderStep.CancelledOnNewPhone ->
            DeviceTransferStatusIcon(imageVector = NovaIcons.AlertOutlined, tint = PolkadotTheme.colors.fg.warning)

        else -> DeviceTransferIllustration()
    }
}

@Composable
private fun SenderDetails(step: DeviceTransferSenderStep, newPhone: DeviceTransferPhoneModel) {
    when (step) {
        DeviceTransferSenderStep.Connecting -> {
            DeviceTransferDeviceCard(model = newPhone.model, detail = newPhone.operatingSystem)
            DeviceTransferWaitingRow(text = stringResource(RCommon.string.device_transfer_waiting_secure_connection))
        }

        is DeviceTransferSenderStep.SendingData -> DataProgress(fraction = step.fraction, detail = null)

        DeviceTransferSenderStep.SendingFiles -> {
            DeviceTransferDoneRow(text = stringResource(RCommon.string.device_transfer_progress_data))
            DeviceTransferWaitingRow(text = stringResource(RCommon.string.device_transfer_sender_files))
        }

        is DeviceTransferSenderStep.Reconnecting -> {
            val fraction = step.lastDataFraction
            if (fraction != null) {
                DataProgress(
                    fraction = fraction,
                    detail = stringResource(RCommon.string.device_transfer_progress_paused, (fraction * 100).roundToInt()),
                )
            } else {
                DeviceTransferDoneRow(text = stringResource(RCommon.string.device_transfer_progress_data))
            }
        }

        DeviceTransferSenderStep.Finishing -> {
            DeviceTransferDoneRow(text = stringResource(RCommon.string.device_transfer_progress_data))
            DeviceTransferWaitingRow(text = stringResource(RCommon.string.device_transfer_sender_waiting_new_phone, newPhone.model))
        }

        DeviceTransferSenderStep.CancelledOnNewPhone -> Unit
    }
}

@Composable
private fun DataProgress(fraction: Float, detail: String?) {
    DeviceTransferProgressBar(
        label = stringResource(RCommon.string.device_transfer_progress_data),
        fraction = fraction,
        detail = detail,
    )
}

@Composable
private fun SenderButton(@StringRes textRes: Int, style: PolkadotButtonStyle, onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(textRes),
        style = style,
        onClick = onClick,
    )
}

@StringRes
private fun DeviceTransferSenderStep.titleRes(): Int = when (this) {
    DeviceTransferSenderStep.Connecting -> RCommon.string.device_transfer_sender_title_connecting
    is DeviceTransferSenderStep.SendingData,
    DeviceTransferSenderStep.SendingFiles -> RCommon.string.device_transfer_sender_title_sending

    is DeviceTransferSenderStep.Reconnecting -> RCommon.string.device_transfer_receiver_title_connection_lost
    DeviceTransferSenderStep.Finishing -> RCommon.string.device_transfer_receiver_title_finishing
    DeviceTransferSenderStep.CancelledOnNewPhone -> RCommon.string.device_transfer_receiver_title_cancelled
}

@StringRes
private fun DeviceTransferSenderStep.messageRes(): Int? = when (this) {
    is DeviceTransferSenderStep.SendingData,
    DeviceTransferSenderStep.SendingFiles -> RCommon.string.device_transfer_sender_body_sending

    is DeviceTransferSenderStep.Reconnecting -> RCommon.string.device_transfer_sender_body_connection_lost
    DeviceTransferSenderStep.CancelledOnNewPhone -> RCommon.string.device_transfer_sender_body_cancelled
    DeviceTransferSenderStep.Connecting,
    DeviceTransferSenderStep.Finishing -> null
}

@Preview
@Composable
private fun DeviceTransferSenderContentPreview() {
    PolkadotTheme {
        DeviceTransferSenderContent(
            state = DeviceTransferSenderUiState(
                step = DeviceTransferSenderStep.SendingData(fraction = 0.42f),
                newPhone = DeviceTransferPhoneModel(model = "Pixel 10 Pro", operatingSystem = "Android 17"),
                isCancelConfirmationVisible = false,
            ),
            onCancelClick = {},
            onBackToChatsClick = {},
        )
    }
}
