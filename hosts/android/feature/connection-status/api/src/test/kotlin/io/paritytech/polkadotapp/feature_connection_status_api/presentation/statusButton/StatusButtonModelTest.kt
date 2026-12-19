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
import io.paritytech.polkadotapp.common.R as RCommon

class StatusButtonModelTest {
    @Test
    fun `each network dot takes the colour of its state`() {
        val table = listOf(
            healthy to NetworkState.Fine,
            production(share = 0.6f) to NetworkState.Fine,
            production(share = 0.3f) to NetworkState.Slow,
            production(share = 0.1f) to NetworkState.Slow,
            ChainHealthIndicator.Outage to NetworkState.Offline,
            ChainHealthIndicator.Disconnected to NetworkState.Offline,
            ChainHealthIndicator.Offline to NetworkState.Offline,
            ChainHealthIndicator.Unavailable to NetworkState.Offline,
            ChainHealthIndicator.Connecting to NetworkState.Connecting,
        )

        val dots = table.map { (indicator, _) -> StatusButtonModel.from(model(IndicatorRow.People to indicator)).dots.single().state }

        assertEquals(table.map { it.second }, dots)
    }

    @Test
    fun `the centre names the one worst network or shows that several share the worst state`() {
        val centres = listOf(
            model(IndicatorRow.People to healthy, IndicatorRow.Bulletin to healthy),
            model(IndicatorRow.People to healthy, IndicatorRow.Bulletin to production(share = 0.3f)),
            model(IndicatorRow.People to production(share = 0.3f), IndicatorRow.Bulletin to production(share = 0.1f)),
            model(IndicatorRow.People to ChainHealthIndicator.Outage, IndicatorRow.Bulletin to ChainHealthIndicator.Offline),
            model(IndicatorRow.People to ChainHealthIndicator.Connecting, IndicatorRow.Bulletin to ChainHealthIndicator.Connecting),
        ).map { StatusButtonModel.from(it).centre }

        assertEquals(
            listOf(
                StatusCentre.Empty,
                StatusCentre.Network(IndicatorRow.Bulletin, NetworkState.Slow),
                StatusCentre.Several(NetworkState.Slow),
                StatusCentre.Several(NetworkState.Offline),
                StatusCentre.Several(NetworkState.Connecting),
            ),
            centres,
        )
    }

    @Test
    fun `a single worst network is named even when milder problems exist`() {
        val state = StatusButtonModel.from(
            model(
                IndicatorRow.People to production(share = 0.3f),
                IndicatorRow.AssetHub to ChainHealthIndicator.Disconnected,
                IndicatorRow.Bulletin to production(share = 0.1f),
            )
        )

        assertEquals(StatusCentre.Network(IndicatorRow.AssetHub, NetworkState.Offline), state.centre)
    }

    @Test
    fun `the screen-reader label names the worst problem`() {
        val fine = StatusButtonModel.from(model(IndicatorRow.People to healthy))
        val troubled = StatusButtonModel.from(
            model(
                IndicatorRow.People to production(share = 0.3f),
                IndicatorRow.StatementStore to ChainHealthIndicator.Disconnected,
            )
        )

        assertEquals(
            listOf(
                null,
                NetworkProblem(RCommon.string.chain_health_statement_store, RCommon.string.chain_health_state_disconnected),
            ),
            listOf(fine.worstProblem, troubled.worstProblem),
        )
    }
}

private val healthy = ChainHealthIndicator.Healthy(liveness = null)

private fun production(share: Float) = ChainHealthIndicator.Production(ChainLiveness(share = share, blockInterval = 6.seconds))

private fun model(vararg rows: Pair<IndicatorRow, ChainHealthIndicator>) = ChainHealthIndicatorsModel(
    rows.map { (row, indicator) -> ChainHealthItemModel(row, indicator) }.toImmutableList()
)
