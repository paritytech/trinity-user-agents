package io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling.SyncPeerChannelSignaling
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.connection.DeviceTransferConnection
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.ReconnectableDataTransport
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.session.DeviceTransferRole
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannelFactory
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel

class DeviceTransferSession(
    val requestId: DeviceTransferRequestId,
    val role: DeviceTransferRole,
    private val signaling: SyncPeerChannelSignaling,
    private val sessionTransport: DeviceTransferSessionTransport,
    private val peerChannelFactory: PeerChannelFactory,
    private val timeProvider: TimeProvider,
    private val scope: CoroutineScope,
    private val peerFound: CompletableDeferred<Unit>,
) {
    fun connect(): ReconnectableDataTransport = DeviceTransferConnection(
        requestId = requestId,
        role = role,
        signaling = signaling,
        peerChannelFactory = peerChannelFactory,
        timeProvider = timeProvider,
        scope = scope,
    )

    suspend fun awaitPeerFound() {
        peerFound.await()
    }

    suspend fun sendRejection(): Result<Unit> = sessionTransport.sendRejection()

    suspend fun awaitRejection() {
        sessionTransport.awaitRejection()
    }

    fun dispose() {
        scope.cancel()
    }
}
