package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicator
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthItemModel
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainLiveness
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.IndicatorRow
import kotlinx.collections.immutable.toImmutableList
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

class NetworksPopoverModelTest {
    private val mixed = ChainHealthIndicatorsModel(
        listOf(
            ChainHealthItemModel(IndicatorRow.People, ChainHealthIndicator.Healthy(liveness = null)),
            ChainHealthItemModel(IndicatorRow.AssetHub, ChainHealthIndicator.Production(ChainLiveness(share = 0.3f, blockInterval = 6.seconds))),
            ChainHealthItemModel(IndicatorRow.Bulletin, ChainHealthIndicator.Disconnected),
            ChainHealthItemModel(IndicatorRow.StatementStore, ChainHealthIndicator.Connecting),
        ).toImmutableList()
    )

    @Test
    fun `networks with trouble are listed first`() {
        val rows = NetworksPopoverModel.from(mixed).rows.map { it.row }

        assertEquals(listOf(IndicatorRow.Bulletin, IndicatorRow.StatementStore, IndicatorRow.AssetHub, IndicatorRow.People), rows)
    }

    @Test
    fun `each network state lights its own number of signal bars`() {
        val bars = NetworksPopoverModel.from(mixed).rows.associate { it.state to it.bars }

        assertEquals(
            mapOf(
                NetworkState.Offline to SignalBars(lit = 0, filling = false),
                NetworkState.Connecting to SignalBars(lit = 0, filling = true),
                NetworkState.Slow to SignalBars(lit = 2, filling = false),
                NetworkState.Fine to SignalBars(lit = 4, filling = false),
            ),
            bars,
        )
    }
}
