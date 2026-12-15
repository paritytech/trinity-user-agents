package io.paritytech.polkadotapp.feature_connection_status_impl.presentation.mixin.mapper

import io.paritytech.polkadotapp.feature_connection_status_api.domain.model.ChainConnectionPresentation
import io.paritytech.polkadotapp.feature_connection_status_api.domain.model.ChainHealth
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

class StatementStoreIndicatorMapperTest {
    @Test
    fun `is connected when the socket is connected and no subscription is open`() {
        assertEquals(
            ChainHealthIndicator.Healthy(liveness = null),
            connected().statementStoreIndicator(StatementStoreActivity.Idle),
        )
    }

    @Test
    fun `is connecting when the socket is connected and a subscription still waits`() {
        assertEquals(
            ChainHealthIndicator.Connecting,
            connected().statementStoreIndicator(StatementStoreActivity.Waiting),
        )
    }

    @Test
    fun `is connected when the socket is connected and the peer has answered`() {
        assertEquals(
            ChainHealthIndicator.Healthy(liveness = null),
            connected().statementStoreIndicator(StatementStoreActivity.Answered),
        )
    }

    @Test
    fun `is unavailable when the socket is connected and a subscription failed`() {
        assertEquals(
            ChainHealthIndicator.Unavailable,
            connected().statementStoreIndicator(StatementStoreActivity.Failed),
        )
    }

    @Test
    fun `follows the chain whatever the subscriptions when the chain is not connected`() {
        val states = mapOf(
            ChainConnectionPresentation.Connecting to ChainHealthIndicator.Connecting,
            ChainConnectionPresentation.Disconnected to ChainHealthIndicator.Disconnected,
            ChainConnectionPresentation.Offline to ChainHealthIndicator.Offline,
        )

        states.forEach { (connection, expected) ->
            StatementStoreActivity.entries.forEach { activity ->
                assertEquals("$connection $activity", expected, health(connection).statementStoreIndicator(activity))
            }
        }
    }

    @Test
    fun `stays connecting when the chain is not monitored`() {
        StatementStoreActivity.entries.forEach { activity ->
            assertEquals("$activity", ChainHealthIndicator.Connecting, null.statementStoreIndicator(activity))
        }
    }

    private fun connected() = health(ChainConnectionPresentation.Connected)

    private fun health(connection: ChainConnectionPresentation) = ChainHealth(
        chainId = "people",
        chainName = "People",
        connection = connection,
        expectedBlockTime = 2.seconds,
        readings = emptyList(),
    )
}
