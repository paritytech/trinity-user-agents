package io.paritytech.polkadotapp.feature_statement_store_impl.data

import com.google.gson.Gson
import io.novasama.substrate_sdk_android.encrypt.SignatureWrapper
import io.novasama.substrate_sdk_android.wsrpc.SocketService
import io.novasama.substrate_sdk_android.wsrpc.request.DeliveryType
import io.novasama.substrate_sdk_android.wsrpc.request.runtime.RuntimeRequest
import io.novasama.substrate_sdk_android.wsrpc.response.RpcResponse
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ChainConnection
import io.paritytech.polkadotapp.feature_statement_store_api.data.Statement
import io.paritytech.polkadotapp.feature_statement_store_api.data.models.StatementStoreMessageProof
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock

class RealStatementStoreServiceTest {
    private val chainRegistry: ChainRegistry = mock(ChainRegistry::class.java)
    private val connection: ChainConnection = mock(ChainConnection::class.java)
    private val socketService: SocketService = mock(SocketService::class.java)
    private val service = RealStatementStoreService(
        chainRegistry,
        KnownChains(people = PEOPLE, assetHub = "hub", bulletIn = "bulletin", hydration = null),
        Gson(),
    )

    @Before
    fun setUp() = runBlocking<Unit> {
        whenever(chainRegistry.getConnection(PEOPLE)).thenReturn(connection)
        whenever(connection.socketService).thenReturn(socketService)
    }

    // A light client parses every hex parameter strictly and rejects one without the 0x prefix, which
    // a full node accepts, so a missing prefix only shows on the light client: no message is sent.
    @Test
    fun `a submitted statement is sent as 0x-prefixed hex`() = runBlocking<Unit> {
        val sent = mutableListOf<RuntimeRequest>()
        whenever(socketService.executeRequest(any<RuntimeRequest>(), any<DeliveryType>(), any())).thenAnswer { invocation ->
            sent += invocation.getArgument<RuntimeRequest>(0)
            invocation.getArgument<SocketService.ResponseListener<RpcResponse>>(2)
                .onNext(RpcResponse(jsonrpc = "2.0", result = mapOf("status" to "new"), id = 1, error = null))
            mock(SocketService.Cancellable::class.java)
        }

        service.submitStatementOnce(statement()).getOrThrow()

        val encoded = sent.single().params.single() as String
        assertEquals("0x", encoded.take(2))
    }

    private fun statement() = Statement(
        proof = StatementStoreMessageProof(SignatureWrapper.Sr25519(ByteArray(64)), ByteArray(32)),
        body = Statement.Body(expiry = 1u, data = byteArrayOf(1)),
    )

    private companion object {
        const val PEOPLE = "people"
    }
}
