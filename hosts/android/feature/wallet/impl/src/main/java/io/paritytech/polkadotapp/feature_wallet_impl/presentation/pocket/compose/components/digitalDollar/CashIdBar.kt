package io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.digitalDollar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarCircleButton
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarPill
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowLeft
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun CashIdBar(onBack: () -> Unit) {
    val title = stringResource(RCommon.string.id_bar_cash_title)

    Row(
        horizontalArrangement = Arrangement.spacedBy(IdBarMetrics.Gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IdBarCircleButton(
            icon = NovaIcons.ArrowLeft,
            contentDescription = stringResource(RCommon.string.common_back),
            onClick = onBack,
        )

        IdBarPill(
            title = title,
            contentDescription = title,
            onClick = null,
        )
    }
}
