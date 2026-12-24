package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.compose.components

import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.AlertOutlined
import io.paritytech.polkadotapp.design.components.icon.vectors.CheckCircleOutlined
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferDeviceCard
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferDoneRow
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferIllustration
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferProgressBar
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferScreenLayout
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferStatusIcon
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferWaitingRow
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.icons.WiFiOff
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferActivationState
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferProgressModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverStep
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverUiState
import kotlin.math.roundToInt
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun DeviceTransferReceiverContent(
    state: DeviceTransferReceiverUiState,
    onTransferClick: () -> Unit,
    onCancelClick: () -> Unit,
    onNoAccessClick: () -> Unit,
    onMakeThisPhoneActiveClick: () -> Unit,
    onContinueClick: () -> Unit,
) {
    val step = state.step

    DeviceTransferScreenLayout(
        title = stringResource(step.titleRes()),
        message = step.messageRes()?.let { stringResource(it) },
        header = { ReceiverHeader(step) },
        details = { ReceiverDetails(step, state.oldPhone) },
        buttons = {
            ReceiverButtons(
                step = step,
                offersActivation = state.offersActivation,
                onTransferClick = onTransferClick,
                onCancelClick = onCancelClick,
                onNoAccessClick = onNoAccessClick,
                onMakeThisPhoneActiveClick = onMakeThisPhoneActiveClick,
                onContinueClick = onContinueClick,
            )
        },
    )
}

@Composable
private fun ReceiverHeader(step: DeviceTransferReceiverStep) {
    when (step) {
        DeviceTransferReceiverStep.ActivePhoneUnknown,
        DeviceTransferReceiverStep.Declined,
        DeviceTransferReceiverStep.CancelledOnOldPhone ->
            DeviceTransferStatusIcon(imageVector = NovaIcons.AlertOutlined, tint = PolkadotTheme.colors.fg.warning)

        DeviceTransferReceiverStep.Failed ->
            DeviceTransferStatusIcon(imageVector = NovaIcons.AlertOutlined, tint = PolkadotTheme.colors.fg.error)

        is DeviceTransferReceiverStep.Reconnecting ->
            DeviceTransferStatusIcon(imageVector = WiFiOff, tint = PolkadotTheme.colors.fg.warning)

        DeviceTransferReceiverStep.Done ->
            DeviceTransferStatusIcon(imageVector = NovaIcons.CheckCircleOutlined, tint = PolkadotTheme.colors.fg.success)

        else -> DeviceTransferIllustration()
    }
}

@Composable
private fun ReceiverDetails(step: DeviceTransferReceiverStep, oldPhone: DeviceTransferPhoneModel?) {
    when (step) {
        DeviceTransferReceiverStep.Waiting -> {
            oldPhone?.let { ActiveOldPhoneCard(it) }
            DeviceTransferWaitingRow(text = stringResource(RCommon.string.device_transfer_waiting_old_phone))
        }

        DeviceTransferReceiverStep.Connecting -> {
            oldPhone?.let { DeviceTransferDeviceCard(model = it.model, detail = it.operatingSystem) }
            DeviceTransferWaitingRow(text = stringResource(RCommon.string.device_transfer_waiting_secure_connection))
        }

        is DeviceTransferReceiverStep.Transferring -> TransferProgress(step.progress)

        is DeviceTransferReceiverStep.Reconnecting -> step.lastProgress?.let { progress ->
            DeviceTransferProgressBar(
                label = stringResource(progress.labelRes()),
                fraction = progress.fraction,
                detail = stringResource(RCommon.string.device_transfer_progress_paused, progress.percent()),
            )
        }

        DeviceTransferReceiverStep.Finishing -> {
            DeviceTransferDoneRow(text = stringResource(RCommon.string.device_transfer_progress_data))
            DeviceTransferProgressBar(label = stringResource(RCommon.string.device_transfer_progress_files), fraction = 1f, detail = null)
        }

        DeviceTransferReceiverStep.Declined -> oldPhone?.let { ActiveOldPhoneCard(it) }

        else -> Unit
    }
}

@Composable
private fun ActiveOldPhoneCard(oldPhone: DeviceTransferPhoneModel) {
    DeviceTransferDeviceCard(
        model = oldPhone.model,
        detail = stringResource(RCommon.string.device_transfer_device_active_now, oldPhone.operatingSystem),
    )
}

@Composable
private fun TransferProgress(progress: DeviceTransferProgressModel) {
    when (progress) {
        is DeviceTransferProgressModel.Data -> DeviceTransferProgressBar(
            label = stringResource(RCommon.string.device_transfer_progress_data),
            fraction = progress.fraction,
            detail = null,
        )

        is DeviceTransferProgressModel.Files -> {
            val context = LocalContext.current
            DeviceTransferDoneRow(text = stringResource(RCommon.string.device_transfer_progress_data))
            DeviceTransferProgressBar(
                label = stringResource(RCommon.string.device_transfer_progress_files),
                fraction = progress.fraction,
                detail = stringResource(
                    RCommon.string.device_transfer_progress_bytes,
                    Formatter.formatShortFileSize(context, progress.received.inWholeBytes),
                    Formatter.formatShortFileSize(context, progress.total.inWholeBytes),
                ),
            )
        }
    }
}

@Composable
private fun ReceiverButtons(
    step: DeviceTransferReceiverStep,
    offersActivation: Boolean,
    onTransferClick: () -> Unit,
    onCancelClick: () -> Unit,
    onNoAccessClick: () -> Unit,
    onMakeThisPhoneActiveClick: () -> Unit,
    onContinueClick: () -> Unit,
) {
    when (step) {
        DeviceTransferReceiverStep.Start ->
            ReceiverButton(RCommon.string.device_transfer_receiver_action_transfer, PolkadotButtonStyle.primary(), onTransferClick)

        DeviceTransferReceiverStep.ActivePhoneUnknown ->
            ReceiverButton(RCommon.string.device_transfer_make_active_action, PolkadotButtonStyle.primary(), onMakeThisPhoneActiveClick)

        DeviceTransferReceiverStep.Waiting -> {
            if (offersActivation) {
                ReceiverButton(RCommon.string.device_transfer_receiver_action_no_access, PolkadotButtonStyle.secondary(), onNoAccessClick)
            }
            ReceiverButton(RCommon.string.common_cancel, PolkadotButtonStyle.ghost(), onCancelClick)
        }

        DeviceTransferReceiverStep.Connecting ->
            ReceiverButton(RCommon.string.common_cancel, PolkadotButtonStyle.ghost(), onCancelClick)

        is DeviceTransferReceiverStep.Transferring,
        is DeviceTransferReceiverStep.Reconnecting ->
            ReceiverButton(RCommon.string.device_transfer_receiver_action_cancel_transfer, PolkadotButtonStyle.ghost(), onCancelClick)

        DeviceTransferReceiverStep.Finishing -> Unit

        DeviceTransferReceiverStep.Done ->
            ReceiverButton(RCommon.string.common_continue, PolkadotButtonStyle.primary(), onContinueClick)

        DeviceTransferReceiverStep.Declined -> {
            ReceiverButton(RCommon.string.device_transfer_receiver_action_send_new_request, PolkadotButtonStyle.primary(), onTransferClick)
            ReceiverButton(RCommon.string.device_transfer_receiver_action_no_access, PolkadotButtonStyle.ghost(), onNoAccessClick)
        }

        DeviceTransferReceiverStep.CancelledOnOldPhone,
        DeviceTransferReceiverStep.Failed -> {
            ReceiverButton(RCommon.string.device_transfer_receiver_action_try_again, PolkadotButtonStyle.primary(), onTransferClick)
            ReceiverButton(RCommon.string.device_transfer_receiver_action_no_access, PolkadotButtonStyle.ghost(), onNoAccessClick)
        }
    }
}

@Composable
private fun ReceiverButton(@StringRes textRes: Int, style: PolkadotButtonStyle, onClick: () -> Unit) {
    PolkadotTextButton(
        modifier = Modifier.fillMaxWidth(),
        text = stringResource(textRes),
        style = style,
        onClick = onClick,
    )
}

@StringRes
private fun DeviceTransferReceiverStep.titleRes(): Int = when (this) {
    DeviceTransferReceiverStep.Start -> RCommon.string.device_transfer_receiver_title_start
    DeviceTransferReceiverStep.ActivePhoneUnknown -> RCommon.string.device_transfer_receiver_title_active_phone_unknown
    DeviceTransferReceiverStep.Waiting -> RCommon.string.device_transfer_receiver_title_waiting
    DeviceTransferReceiverStep.Connecting -> RCommon.string.device_transfer_receiver_title_connecting
    is DeviceTransferReceiverStep.Transferring -> RCommon.string.device_transfer_receiver_title_transferring
    is DeviceTransferReceiverStep.Reconnecting -> RCommon.string.device_transfer_receiver_title_connection_lost
    DeviceTransferReceiverStep.Finishing -> RCommon.string.device_transfer_receiver_title_finishing
    DeviceTransferReceiverStep.Done -> RCommon.string.device_transfer_receiver_title_done
    DeviceTransferReceiverStep.Declined -> RCommon.string.device_transfer_receiver_title_declined
    DeviceTransferReceiverStep.CancelledOnOldPhone -> RCommon.string.device_transfer_receiver_title_cancelled
    DeviceTransferReceiverStep.Failed -> RCommon.string.device_transfer_receiver_title_failed
}

@StringRes
private fun DeviceTransferReceiverStep.messageRes(): Int? = when (this) {
    DeviceTransferReceiverStep.Start -> RCommon.string.device_transfer_receiver_body_start
    DeviceTransferReceiverStep.ActivePhoneUnknown -> RCommon.string.device_transfer_receiver_body_active_phone_unknown
    DeviceTransferReceiverStep.Waiting -> RCommon.string.device_transfer_receiver_body_waiting
    DeviceTransferReceiverStep.Connecting -> null
    is DeviceTransferReceiverStep.Transferring,
    DeviceTransferReceiverStep.Finishing -> RCommon.string.device_transfer_receiver_body_transferring

    is DeviceTransferReceiverStep.Reconnecting -> RCommon.string.device_transfer_receiver_body_connection_lost
    DeviceTransferReceiverStep.Done -> RCommon.string.device_transfer_receiver_body_done
    DeviceTransferReceiverStep.Declined -> RCommon.string.device_transfer_receiver_body_declined
    DeviceTransferReceiverStep.CancelledOnOldPhone -> RCommon.string.device_transfer_receiver_body_cancelled
    DeviceTransferReceiverStep.Failed -> RCommon.string.device_transfer_receiver_body_failed
}

@StringRes
private fun DeviceTransferProgressModel.labelRes(): Int = when (this) {
    is DeviceTransferProgressModel.Data -> RCommon.string.device_transfer_progress_data
    is DeviceTransferProgressModel.Files -> RCommon.string.device_transfer_progress_files
}

private fun DeviceTransferProgressModel.percent(): Int = (fraction * 100).roundToInt()

@Preview
@Composable
private fun DeviceTransferReceiverContentPreview() {
    PolkadotTheme {
        DeviceTransferReceiverContent(
            state = DeviceTransferReceiverUiState(
                step = DeviceTransferReceiverStep.Transferring(
                    DeviceTransferProgressModel.Files(fraction = 0.64f, received = 1_200_000_000.bytes, total = 1_900_000_000.bytes),
                ),
                oldPhone = DeviceTransferPhoneModel(model = "iPhone 15", operatingSystem = "iOS 26.0"),
                offersActivation = false,
                sheet = null,
                activation = DeviceTransferActivationState.IDLE,
            ),
            onTransferClick = {},
            onCancelClick = {},
            onNoAccessClick = {},
            onMakeThisPhoneActiveClick = {},
            onContinueClick = {},
        )
    }
}
