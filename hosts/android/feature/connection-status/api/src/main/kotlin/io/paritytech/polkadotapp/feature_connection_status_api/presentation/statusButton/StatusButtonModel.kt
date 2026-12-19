package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import androidx.annotation.StringRes
import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.labelRes
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicator
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthItemModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.IndicatorRow
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ProductionBand
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.nameRes
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList

internal enum class NetworkState(val severity: Int) {
    Fine(severity = 0),
    Slow(severity = 1),
    Connecting(severity = 2),
    Offline(severity = 3),
}

@Immutable
internal data class NetworkDot(val row: IndicatorRow, val state: NetworkState)

@Immutable
internal data class NetworkProblem(@StringRes val nameRes: Int, @StringRes val labelRes: Int)

internal sealed interface StatusCentre {
    data object Empty : StatusCentre

    data class Network(val row: IndicatorRow, val state: NetworkState) : StatusCentre

    data class Several(val state: NetworkState) : StatusCentre
}

@Immutable
internal data class StatusButtonState(
    val dots: ImmutableList<NetworkDot>,
    val centre: StatusCentre,
    val worstProblem: NetworkProblem?,
)

internal object StatusButtonModel {
    fun from(model: ChainHealthIndicatorsModel): StatusButtonState {
        val problems = model.rows.filter { it.networkState() != NetworkState.Fine }
        val worstState = problems.map { it.networkState() }.maxByOrNull { it.severity }
        val worst = problems.filter { it.networkState() == worstState }

        return StatusButtonState(
            dots = model.rows.map { NetworkDot(it.row, it.networkState()) }.toImmutableList(),
            centre = when {
                worstState == null -> StatusCentre.Empty
                worst.size == 1 -> StatusCentre.Network(worst.single().row, worstState)
                else -> StatusCentre.Several(worstState)
            },
            worstProblem = worst.firstOrNull()?.problem(),
        )
    }
}

internal fun ChainHealthItemModel.networkState(): NetworkState = when (val indicator = indicator) {
    is ChainHealthIndicator.Healthy -> NetworkState.Fine
    is ChainHealthIndicator.Production ->
        if (indicator.band == ProductionBand.Plain) NetworkState.Fine else NetworkState.Slow
    ChainHealthIndicator.Connecting -> NetworkState.Connecting
    ChainHealthIndicator.Outage,
    ChainHealthIndicator.Disconnected,
    ChainHealthIndicator.Offline,
    ChainHealthIndicator.Unavailable,
    -> NetworkState.Offline
}

internal fun ChainHealthItemModel.problem(): NetworkProblem = NetworkProblem(row.nameRes(), labelRes())
