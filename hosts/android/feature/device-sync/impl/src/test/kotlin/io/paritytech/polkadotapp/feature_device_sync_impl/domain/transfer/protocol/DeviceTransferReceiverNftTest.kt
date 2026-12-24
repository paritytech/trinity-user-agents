package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.X25519PrivateKey
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.sendSyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.subscribeSyncMessages
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.sendControl
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntityApplier
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncUpdate
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftPurse
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import io.paritytech.polkadotapp.tools_media_connection_api.domain.UseCaseData
import io.paritytech.polkadotapp.tools_media_connection_api.domain.UseCaseId
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Instant

class DeviceTransferReceiverNftTest {
    private val coreDeviceTransferUseCase = mockk<CoreDeviceTransferUseCase>()
    private val oldPhone = ConnectedTransport()
    private val newPhone = ConnectedTransport().also { it.connectTo(oldPhone) }
    private val receiver = DeviceTransferReceiver(
        senderInstallationId = ByteArray(32) { 2 }.toDataByteArray(),
        applier = SyncEntityApplier(mockk(), mockk(), mockk(), mockk(), mockk(), coreDeviceTransferUseCase),
        checkpointStorage = mockk { every { getCheckpoint(any()) } returns null },
        ourDeviceKeypairProvider = mockk(relaxed = true),
        fileTransferFactory = mockk(relaxed = true),
        filePuller = mockk(),
    )

    // The old phone waits for each update to be acknowledged, so a missing answer would stop chats and coins too.
    @Test
    fun `acknowledges NFT data that the core cannot store and completes the transfer`() = runTest {
        coEvery { coreDeviceTransferUseCase.apply(any()) } returns Result.failure(IllegalStateException("no session"))
        val outcome = async { receiver.run(newPhone) }

        oldPhone.sendControl(DeviceTransferControl.SenderStarted(deviceKey(), totalChanges = 1))
        oldPhone.sendSyncMessage(SyncMessage.Update(nftUpdate(id = 7u)))
        val acknowledged = oldPhone.subscribeSyncMessages().filterIsInstance<SyncMessage.Ack>().first()
        oldPhone.sendControl(DeviceTransferControl.SenderCompleted)

        assertEquals(7u, acknowledged.updateId)
        assertEquals(DeviceTransferReceiverOutcome.Completed, outcome.await())
    }

    private fun deviceKey() = X25519PrivateKey.fromDerivedBytes(ByteArray(X25519PrivateKey.SIZE_BYTES) { 1 })

    private fun nftUpdate(id: UInt) = SyncUpdate(
        id = id,
        entities = listOf(SyncEntity.NftPurses(listOf(nftPurse()))),
        timePoint = Instant.fromEpochMilliseconds(1_000),
    )

    /** One end of an open connection. What it sends arrives at the end it is connected to. */
    private class ConnectedTransport : ReconnectableDataTransport {
        private lateinit var peer: ConnectedTransport
        private val received = mutableMapOf<UseCaseId, MutableSharedFlow<UseCaseData>>()

        override val state = MutableStateFlow(DataTransportState.Open)

        fun connectTo(other: ConnectedTransport) {
            peer = other
            other.peer = this
        }

        override fun subscribeMessages(id: UseCaseId): Flow<UseCaseData> = receivedOver(id)

        override suspend fun send(id: UseCaseId, data: UseCaseData) = peer.receivedOver(id).emit(data)

        override suspend fun awaitOpen() = Unit

        override suspend fun awaitSendBufferEmpty() = Unit

        override fun isOpen(): Boolean = true

        override fun reconnect() = error("the receiver must not reconnect")

        private fun receivedOver(id: UseCaseId) = received.getOrPut(id) { MutableSharedFlow(replay = 10) }
    }
}
