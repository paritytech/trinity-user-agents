package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest.compose.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest.PairRequestDeviceUiModel
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun ConnectingContent(
    device: PairRequestDeviceUiModel,
    stallReport: @Composable () -> Unit,
    onCancelClicked: () -> Unit,
) {
    PairRequestDialogColumn(verticalArrangement = Arrangement.spacedBy(48.dp)) {
        PairRequestDialogTitle(stringResource(RCommon.string.pair_request_connecting_title))

        PairRequestDeviceHeader(device = device)

        stallReport()

        PairRequestTwoActionRow(
            cancelEnabled = false,
            primaryEnabled = false,
            primaryLoading = true,
            primaryText = stringResource(RCommon.string.pair_request_link_action),
            onCancelClicked = onCancelClicked,
            onPrimaryClicked = {},
        )
    }
}
