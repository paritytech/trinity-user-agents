package io.paritytech.polkadotapp.chains.multiNetwork.connection

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.novasama.substrate_sdk_android.wsrpc.SocketService
import io.novasama.substrate_sdk_android.wsrpc.state.SocketStateMachine.State
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Test

private const val NODE = "wss://people.stack.example"

class ChainConnectionTest {
    private val stateObserver = CompletableDeferred<(State) -> Unit>()
    private val socketService = mockk<SocketService>(relaxed = true) {
        every { addStateObserver(any()) } answers { stateObserver.complete(firstArg()) }
    }

    private val connection = ChainConnection(
        socketService = socketService,
        refCounter = mockk(),
        nodeAutobalancer = mockk { every { connectionUrlFlow(any(), any(), any()) } returns emptyFlow() },
        chain = mockk(relaxed = true),
        networkStateService = mockk(),
        shortLivedConnectionDetector = mockk { every { nodeChangeEvents(any()) } returns emptyFlow() },
    )

    @After
    fun finish() = connection.finish()

    // Once a moved chain's storage is dropped, its updaters need every value again, and the node they are on may be the
    // one the stack names. A switch to the same URL reconnects the socket, which sends every subscription again.
    @Test
    fun `a reconnect returns to the node in use`() = runTest {
        stateObserver.await().invoke(connectedTo(NODE))
        connection.state.first { it is State.Connected }

        connection.reconnect()

        verify { socketService.switchUrl(NODE) }
    }

    private fun connectedTo(url: String) = State.Connected(
        url = url,
        toResendOnReconnect = emptySet(),
        unknownSubscriptionResponses = emptyMap(),
        waitingForResponse = emptyMap(),
        subscriptions = emptySet(),
    )
}
