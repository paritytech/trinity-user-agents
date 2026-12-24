package io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.connection

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling.SyncOfferId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling.SyncPeerChannelSignaling
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferConstants
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.ReconnectableDataTransport
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.session.DeviceTransferRole
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannel
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannelFactory
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerConnectionLogger
import io.paritytech.polkadotapp.tools_media_connection_api.domain.UseCaseData
import io.paritytech.polkadotapp.tools_media_connection_api.domain.UseCaseId
import io.paritytech.polkadotapp.tools_media_connection_api.domain.models.MediaConfiguration
import io.paritytech.polkadotapp.tools_media_connection_api.domain.models.isTerminal
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import kotlin.time.Duration.Companion.seconds

class DeviceTransferConnection(
    private val requestId: DeviceTransferRequestId,
    private val role: DeviceTransferRole,
    private val signaling: SyncPeerChannelSignaling,
    private val peerChannelFactory: PeerChannelFactory,
    private val timeProvider: TimeProvider,
    private val scope: CoroutineScope,
) : ReconnectableDataTransport {
    private companion object {
        val CONNECT_TIMEOUT = 45.seconds
        val RECONNECT_DELAY = 5.seconds
    }

    private val connection = MutableStateFlow<ConnectionState>(ConnectionState.Connecting(channel = null))
    private val channelToDrop = MutableStateFlow<PeerChannel?>(null)

    @Volatile
    private var lastPeerActivityAt = timeProvider.now()

    override val state: StateFlow<DataTransportState> = connection
        .map { it.toTransportState() }
        .stateIn(scope, SharingStarted.Eagerly, DataTransportState.Connecting)

    init {
        scope.launch { connectUntilClosed() }
        scope.launch { signaling.observeIncomingEnvelopes().collect { lastPeerActivityAt = timeProvider.now() } }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    override fun subscribeMessages(id: UseCaseId): Flow<UseCaseData> = connection
        .map { it.currentChannel() }
        .distinctUntilChanged()
        .flatMapLatest { channel -> channel?.dataTransport?.subscribeMessages(id) ?: emptyFlow() }

    override suspend fun send(id: UseCaseId, data: UseCaseData) {
        do {
            val channel = awaitOpenChannel()
            val isSent = raceFirst(
                {
                    channel.dataTransport.send(id, data)
                    true
                },
                {
                    connection.first { it !is ConnectionState.Open || it.channel !== channel }
                    false
                },
            )
        } while (!isSent)
    }

    override suspend fun awaitOpen() {
        awaitOpenChannel()
    }

    override suspend fun awaitSendBufferEmpty() {
        (connection.value as? ConnectionState.Open)?.channel?.dataTransport?.awaitSendBufferEmpty()
    }

    override fun isOpen(): Boolean = connection.value is ConnectionState.Open

    override fun reconnect() {
        channelToDrop.value = connection.value.openChannel()
    }

    private suspend fun awaitOpenChannel(): PeerChannel {
        return connection.mapNotNull { it.openChannel() }.first()
    }

    private suspend fun connectUntilClosed() {
        while (timeProvider.now() - lastPeerActivityAt < DeviceTransferConstants.STATEMENT_LIFETIME) {
            val wasOpen = runCancellableCatching { connectOnce() }
                .onFailure { Timber.w(it, "Device transfer $requestId: connection attempt failed") }
                .getOrDefault(false)

            if (wasOpen) lastPeerActivityAt = timeProvider.now()

            delay(RECONNECT_DELAY)
        }

        Timber.w("Device transfer $requestId: no connection and no statement from the peer for ${DeviceTransferConstants.STATEMENT_LIFETIME}")
        connection.value = ConnectionState.Closed
    }

    private suspend fun connectOnce(): Boolean {
        val offerIdAtStart = signaling.activeOfferId()
        offerIdAtStart?.let(signaling::sendReconnected)

        val channel = peerChannelFactory.createSingleConnection(
            signaling = signaling,
            mediaConfiguration = MediaConfiguration.None,
            scope = scope.childScope(supervised = true),
            isInitiator = role == DeviceTransferRole.SENDER,
            logger = PeerConnectionLogger("device-transfer:$requestId"),
        )
        connection.value = ConnectionState.Connecting(channel)
        channel.startConnection()

        return try {
            val isOpened = withTimeoutOrNull(CONNECT_TIMEOUT) { channel.awaitOpenOrEnd(offerIdAtStart) } ?: false
            if (isOpened) {
                connection.value = ConnectionState.Open(channel)
                channel.awaitEnd(offerIdAtStart)
            }
            isOpened
        } finally {
            connection.value = ConnectionState.Connecting(channel = null)
            channel.dispose()
        }
    }

    private suspend fun PeerChannel.awaitOpenOrEnd(offerIdAtStart: SyncOfferId?): Boolean = raceFirst(
        {
            dataTransport.awaitOpen()
            true
        },
        {
            awaitEnd(offerIdAtStart)
            false
        },
    )

    private suspend fun PeerChannel.awaitEnd(offerIdAtStart: SyncOfferId?) = raceFirst<Unit>(
        { connectionState.first { it.isTerminal() } },
        { signaling.awaitReconnectRequestIgnoring(staleOfferId = offerIdAtStart) },
        { channelToDrop.first { it === this } },
    )

    private fun ConnectionState.currentChannel(): PeerChannel? = when (this) {
        is ConnectionState.Connecting -> channel
        is ConnectionState.Open -> channel
        ConnectionState.Closed -> null
    }

    private fun ConnectionState.openChannel(): PeerChannel? = when (this) {
        is ConnectionState.Connecting -> null
        is ConnectionState.Open -> channel
        ConnectionState.Closed -> null
    }

    private fun ConnectionState.toTransportState(): DataTransportState = when (this) {
        is ConnectionState.Connecting -> DataTransportState.Connecting
        is ConnectionState.Open -> DataTransportState.Open
        ConnectionState.Closed -> DataTransportState.Closed
    }

    private sealed interface ConnectionState {
        class Connecting(val channel: PeerChannel?) : ConnectionState

        class Open(val channel: PeerChannel) : ConnectionState

        data object Closed : ConnectionState
    }
}
