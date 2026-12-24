package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import androidx.compose.runtime.Immutable
import androidx.compose.ui.unit.Dp
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.IndicatorRow
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList

internal const val SIGNAL_BAR_COUNT = 4

@Immutable
internal data class SignalBars(val lit: Int, val filling: Boolean)

@Immutable
internal data class NetworkRow(
    val row: IndicatorRow,
    val state: NetworkState,
    val problem: NetworkProblem?,
    val bars: SignalBars,
)

@Immutable
internal data class NetworksPopoverState(val rows: ImmutableList<NetworkRow>)

internal object NetworksPopoverModel {
    private const val SLOW_BARS = 2

    fun from(model: ChainHealthIndicatorsModel): NetworksPopoverState = NetworksPopoverState(
        rows = model.rows
            .map { item ->
                val state = item.networkState()
                NetworkRow(
                    row = item.row,
                    state = state,
                    problem = item.problem().takeIf { state != NetworkState.Fine },
                    bars = state.signalBars(),
                )
            }
            .sortedByDescending { it.state.severity }
            .toImmutableList(),
    )

    fun rowMinHeight(hasProblem: Boolean): Dp =
        if (hasProblem) IdBarMetrics.PopoverRowHeightWithLine else IdBarMetrics.PopoverRowHeight

    private fun NetworkState.signalBars(): SignalBars = when (this) {
        NetworkState.Fine -> SignalBars(lit = SIGNAL_BAR_COUNT, filling = false)
        NetworkState.Slow -> SignalBars(lit = SLOW_BARS, filling = false)
        NetworkState.Offline -> SignalBars(lit = 0, filling = false)
        NetworkState.Connecting -> SignalBars(lit = 0, filling = true)
    }
}
