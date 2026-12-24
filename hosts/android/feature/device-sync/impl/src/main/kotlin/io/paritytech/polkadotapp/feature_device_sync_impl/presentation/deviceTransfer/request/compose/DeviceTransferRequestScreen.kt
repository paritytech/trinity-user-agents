package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.compose

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaBottomSheetSurface
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferConfirmationSheetContent
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferDeviceCard
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.DeviceTransferIllustration
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.DeviceTransferRequestContract
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceTransferRequestScreen(contract: DeviceTransferRequestContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    NovaBottomSheetSurface {
        DeviceTransferRequestSheetContent(
            newPhone = state.newPhone,
            onTransferClick = contract::onTransferClick,
            onDeclineClick = contract::onDeclineClick,
        )
    }

    NovaModalBottomSheet(
        isVisible = state.isPendingPaymentsWarningVisible,
        onDismissRequest = contract::onPendingPaymentsWarningDismissed,
    ) {
        DeviceTransferConfirmationSheetContent(
            title = stringResource(RCommon.string.device_transfer_pending_title),
            message = stringResource(RCommon.string.device_transfer_pending_body),
            points = persistentListOf(),
            confirmText = stringResource(RCommon.string.device_transfer_pending_action_anyway),
            dismissText = stringResource(RCommon.string.device_transfer_request_action_decline),
            isConfirming = false,
            stallReport = {},
            onConfirm = contract::onTransferAnywayClick,
            onDismiss = contract::onDeclineClick,
        )
    }
}

@Composable
private fun DeviceTransferRequestSheetContent(
    newPhone: DeviceTransferPhoneModel,
    onTransferClick: () -> Unit,
    onDeclineClick: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(
                start = PolkadotTheme.spacings.mediumIncreased,
                end = PolkadotTheme.spacings.mediumIncreased,
                top = PolkadotTheme.spacings.extraLarge,
                bottom = PolkadotTheme.spacings.large,
            ),
    ) {
        DeviceTransferIllustration()
        VerticalSpacer { mediumIncreased }
        NovaText(
            text = stringResource(RCommon.string.device_transfer_request_title),
            style = PolkadotTheme.typography.headline.small,
            color = PolkadotTheme.colors.fg.primary,
        )
        VerticalSpacer { small }
        NovaText(
            text = stringResource(RCommon.string.device_transfer_request_body),
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.primary,
        )
        VerticalSpacer { large }
        DeviceTransferDeviceCard(
            model = newPhone.model,
            detail = stringResource(RCommon.string.device_transfer_device_new_phone, newPhone.operatingSystem),
            color = PolkadotTheme.colors.bg.surface.nested,
        )
        VerticalSpacer { large }
        Column(verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased)) {
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(RCommon.string.device_transfer_request_action_transfer),
                style = PolkadotButtonStyle.primary(),
                onClick = onTransferClick,
            )
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(RCommon.string.device_transfer_request_action_decline),
                style = PolkadotButtonStyle.tertiary(),
                onClick = onDeclineClick,
            )
        }
    }
}

@Preview
@Composable
private fun DeviceTransferRequestSheetContentPreview() {
    PolkadotTheme {
        DeviceTransferRequestSheetContent(
            newPhone = DeviceTransferPhoneModel(model = "Pixel 10 Pro", operatingSystem = "Android 17"),
            onTransferClick = {},
            onDeclineClick = {},
        )
    }
}
