package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.feature_device_sync_impl.data.fileTransfer.SyncFileMessageTransport
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import kotlinx.coroutines.coroutineScope
import javax.inject.Inject
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

class SyncFileTransfer(
    private val dataTransport: DataTransport,
    private val locator: SyncFileLocator,
    private val registry: SyncFileChannelRegistry,
    private val peerLogId: String,
    private val noResponseTimeout: Duration,
) {
    class Factory @Inject constructor(
        private val locator: SyncFileLocator,
        private val siblingRegistry: SyncFileChannelRegistry,
    ) {
        private companion object {
            val NO_RESPONSE_TIMEOUT = 30.seconds
        }

        fun create(dataTransport: DataTransport, peerLogId: String): SyncFileTransfer {
            return SyncFileTransfer(dataTransport, locator, siblingRegistry, peerLogId, NO_RESPONSE_TIMEOUT)
        }

        fun createForDeviceTransfer(
            dataTransport: DataTransport,
            peerLogId: String,
            registry: SyncFileChannelRegistry,
        ): SyncFileTransfer {
            return SyncFileTransfer(dataTransport, locator, registry, peerLogId, NO_RESPONSE_TIMEOUT)
        }
    }

    suspend fun run(): Unit = coroutineScope {
        val transport = SyncFileMessageTransport(dataTransport, peerLogId)
        val provider = SyncFileProvider(transport, locator, peerLogId, scope = this)
        val requester = SyncFileRequester(transport, peerLogId, noResponseTimeout, scope = this)
        val registration = registry.register(requester)

        try {
            transport.subscribeMessages().collect { route(it, provider, requester) }
        } finally {
            registry.unregister(registration)
            requester.close()
        }
    }

    private suspend fun route(message: SyncFileMessage, provider: SyncFileProvider, requester: SyncFileRequester) {
        when (message) {
            is SyncFileMessage.FilesRequest -> provider.handle(message)
            is SyncFileMessage.CancelFilesRequest -> provider.cancel(message.requestId)
            is SyncFileMessage.AvailabilityRequest -> provider.handle(message)
            is SyncFileMessage.AvailabilityResponse -> requester.handle(message)
            is SyncFileMessage.FilesResponse -> requester.handle(message)
        }
    }
}
