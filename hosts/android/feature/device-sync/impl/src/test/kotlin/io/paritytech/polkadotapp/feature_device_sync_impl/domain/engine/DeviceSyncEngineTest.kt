package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling.SyncSignalingEnvelope
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.session.OwnDeviceSession
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.test_shared.pairedDesktop
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannelFactory
import io.paritytech.polkadotapp.tools_media_connection_api.domain.signaling.SignalingMessage
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.DeviceSyncCheckpoint
import uniffi.truapi.DeviceSyncException
import kotlin.time.Duration.Companion.seconds

@OptIn(ExperimentalCoroutinesApi::class)
class DeviceSyncEngineTest {
    private val pairedHosts = mockk<PairedHosts>()
    private val channels = mockk<PeerChannelFactory> {
        coEvery { createSingleConnection(any(), any(), any(), any(), any()) } coAnswers { awaitCancellation() }
    }
    private val sent = mutableListOf<ByteArray>()
    private val inactive = Result.failure<DeviceSyncCheckpoint>(DeviceSyncException.NotPaired())

    @Test
    fun `a rolled back replacement reconnects with the original pairing's saved offer`() = runTest {
        val checkpoint = DeviceSyncCheckpoint(outgoingUpdateTime = 123uL, lastSyncOfferId = "desktop-offer")
        coEvery { pairedHosts.deviceSyncCheckpoint(17L) } returnsMany listOf(inactive, Result.success(checkpoint))
        val engine = engine()

        engine.start()
        runCurrent()
        assertEquals(emptyList<ByteArray>(), sent)
        coVerify(exactly = 0) { channels.createSingleConnection(any(), any(), any(), any(), any()) }

        advanceTimeBy(5.seconds)
        runCurrent()
        val envelope = BinaryScale.decodeFromByteArray(SyncSignalingEnvelope.serializer(), sent.single())
        assertEquals("desktop-offer" to SignalingMessage.Reconnected, envelope.offerId to envelope.message)
        coVerify(exactly = 1) { channels.createSingleConnection(any(), any(), any(), any(), any()) }
        engine.dispose()
    }

    @Test
    fun `disposing an inactive pairing cancels its pending checkpoint retry`() = runTest {
        coEvery { pairedHosts.deviceSyncCheckpoint(17L) } returns inactive
        val engine = engine()
        engine.start()
        runCurrent()

        engine.dispose()
        advanceTimeBy(6.seconds)

        coVerify(exactly = 1) { pairedHosts.deviceSyncCheckpoint(17L) }
    }

    private fun TestScope.engine() = DeviceSyncEngine(
        session = OwnDeviceSession(
            host = pairedDesktop().copy(pairingId = 17L),
            ourStatementAccountId = ByteArray(32).intoAccountId(),
            communicationSession = mockk {
                every { subscribeEvents() } returns emptyFlow()
                every { sendMessage(capture(sent)) } returns Unit
            },
            scope = backgroundScope,
        ),
        peerChannelFactory = channels,
        pairedHosts = pairedHosts,
        updateIdProvider = mockk(),
        collectors = emptyList(),
        applier = mockk(),
        localSyncTrigger = mockk(),
        fileTransferFactory = mockk(),
        databaseWriteLock = mockk(),
        timeProvider = mockk(),
        scope = backgroundScope.childScope(),
    )
}
