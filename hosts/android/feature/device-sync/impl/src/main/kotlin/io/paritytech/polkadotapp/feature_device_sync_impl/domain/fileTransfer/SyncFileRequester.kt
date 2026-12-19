package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFile
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileRequest
import io.paritytech.polkadotapp.feature_device_sync_impl.data.fileTransfer.SyncFileMessageTransport
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ChannelResult
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.time.Duration

class SyncFileRequester(
    private val transport: SyncFileMessageTransport,
    private val peerLogId: String,
    private val noResponseTimeout: Duration,
    private val scope: CoroutineScope,
) {
    private class ExpectedFile(val totalSize: InformationSize, val fileHash: DataByteArray)

    private class IncomingFile(val writer: SyncFileWriter) {
        var expected: ExpectedFile? = null
        var outcome: SiblingFileOutcome? = null
    }

    private class ResponseChannels<T> {
        private val channels = ConcurrentHashMap<SyncFileRequestId, Channel<T>>()

        @Volatile
        private var isClosed = false

        fun open(requestId: SyncFileRequestId): ReceiveChannel<T>? {
            val channel = Channel<T>(Channel.UNLIMITED)
            channels[requestId] = channel

            if (isClosed) {
                release(requestId)
                return null
            }
            return channel
        }

        fun deliver(requestId: SyncFileRequestId, response: T) {
            channels[requestId]?.trySend(response)
        }

        fun release(requestId: SyncFileRequestId) {
            channels.remove(requestId)?.close()
        }

        fun closeAll() {
            isClosed = true
            channels.keys.toList().forEach(::release)
        }
    }

    private companion object {
        val NOT_STORED = SiblingFileOutcome.Unavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED)
        val NOT_STORED_AVAILABILITY = FileAvailability.Unavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED)
    }

    private val filesResponses = ResponseChannels<SyncFileMessage.FilesResponse>()
    private val availabilityResponses = ResponseChannels<SyncFileMessage.AvailabilityResponse>()
    private val lastRequestId = AtomicInteger()
    private val providerMessageCount = AtomicLong()

    suspend fun request(
        requests: List<SiblingFileRequest>,
        onBytes: (InformationSize) -> Unit,
    ): List<SiblingFileOutcome> {
        if (requests.isEmpty()) return emptyList()

        val requestId = nextRequestId()
        val responses = filesResponses.open(requestId) ?: return requests.map { SiblingFileOutcome.Interrupted }
        val files = requests.map { IncomingFile(SyncFileWriter(it.destination)) }

        return try {
            val filesRequest = SyncFileMessage.FilesRequest(
                requestId = requestId,
                files = requests.zip(files) { request, file -> RequestedFile(request.file, file.writer.storedBytes()) },
            )
            val isSent = transport.sendCatching(filesRequest)
                .logFailure("SyncFileRequester: failed to send request $requestId to $peerLogId")
                .isSuccess

            if (isSent) receiveFiles(requestId, responses, files, onBytes) else files.map { SiblingFileOutcome.Interrupted }
        } catch (e: CancellationException) {
            scope.launch {
                transport.sendCatching(SyncFileMessage.CancelFilesRequest(requestId))
                    .logFailure("SyncFileRequester: failed to cancel request $requestId to $peerLogId")
            }
            throw e
        } finally {
            filesResponses.release(requestId)
            files.forEach { it.writer.close() }
        }
    }

    suspend fun requestAvailability(files: List<SiblingFile>): List<FileAvailability> {
        if (files.isEmpty()) return emptyList()

        val requestId = nextRequestId()
        val responses = availabilityResponses.open(requestId) ?: return files.map { NOT_STORED_AVAILABILITY }

        val response = try {
            val isSent = transport.sendCatching(SyncFileMessage.AvailabilityRequest(requestId, files))
                .logFailure("SyncFileRequester: failed to send availability request $requestId to $peerLogId")
                .isSuccess

            if (isSent) awaitAvailability(requestId, responses) else null
        } finally {
            availabilityResponses.release(requestId)
        }

        return List(files.size) { index -> response?.availability?.getOrNull(index) ?: NOT_STORED_AVAILABILITY }
    }

    fun handle(response: SyncFileMessage.FilesResponse) {
        providerMessageCount.incrementAndGet()
        filesResponses.deliver(response.requestId, response)
    }

    fun handle(response: SyncFileMessage.AvailabilityResponse) {
        providerMessageCount.incrementAndGet()
        availabilityResponses.deliver(response.requestId, response)
    }

    fun close() {
        filesResponses.closeAll()
        availabilityResponses.closeAll()
    }

    private suspend fun receiveFiles(
        requestId: SyncFileRequestId,
        responses: ReceiveChannel<SyncFileMessage.FilesResponse>,
        files: List<IncomingFile>,
        onBytes: (InformationSize) -> Unit,
    ): List<SiblingFileOutcome> {
        val firstResult = awaitFirstResponse(responses)
        if (firstResult == null) {
            Timber.w("SyncFileRequester: request $requestId to $peerLogId got no response, treating files as not stored")
            return files.map { NOT_STORED }
        }

        var result: ChannelResult<SyncFileMessage.FilesResponse> = firstResult
        while (true) {
            when (val response = result.getOrNull()) {
                is SyncFileMessage.FilesResponse.Header -> files.getOrNull(response.fileIndex)?.let { receiveHeader(it, response, onBytes) }
                is SyncFileMessage.FilesResponse.Chunk -> files.getOrNull(response.fileIndex)?.let { receiveChunk(it, response, onBytes) }
                is SyncFileMessage.FilesResponse.Unavailable ->
                    files.getOrNull(response.fileIndex)?.let { resolve(it, SiblingFileOutcome.Unavailable(response.reason)) }

                is SyncFileMessage.FilesResponse.Completed, null -> return files.map { it.outcome ?: SiblingFileOutcome.Interrupted }
            }
            result = responses.receiveCatching()
        }
    }

    private suspend fun <T> awaitFirstResponse(responses: ReceiveChannel<T>): ChannelResult<T>? {
        while (true) {
            val messageCountBefore = providerMessageCount.get()
            withTimeoutOrNull(noResponseTimeout) { responses.receiveCatching() }?.let { return it }

            if (providerMessageCount.get() == messageCountBefore) return null
        }
    }

    private suspend fun awaitAvailability(
        requestId: SyncFileRequestId,
        responses: ReceiveChannel<SyncFileMessage.AvailabilityResponse>,
    ): SyncFileMessage.AvailabilityResponse? {
        val result = withTimeoutOrNull(noResponseTimeout) { responses.receiveCatching() }
        if (result == null) {
            Timber.w("SyncFileRequester: availability request $requestId to $peerLogId got no response, treating files as not stored")
        }
        return result?.getOrNull()
    }

    private fun receiveHeader(file: IncomingFile, header: SyncFileMessage.FilesResponse.Header, onBytes: (InformationSize) -> Unit) {
        if (file.outcome != null) return

        val expected = ExpectedFile(totalSize = header.totalSize, fileHash = header.fileHash)
        file.expected = expected
        onBytes(file.writer.storedBytes())

        if (file.writer.storedBytes() >= expected.totalSize) complete(file, expected)
    }

    private fun receiveChunk(file: IncomingFile, chunk: SyncFileMessage.FilesResponse.Chunk, onBytes: (InformationSize) -> Unit) {
        if (file.outcome != null) return
        val expected = file.expected ?: return

        try {
            file.writer.write(chunk.data.value, offset = chunk.offset)
        } catch (e: IOException) {
            Timber.e(e, "SyncFileRequester: rejected chunk of request ${chunk.requestId} file ${chunk.fileIndex}")
            file.writer.discard()
            resolve(file, SiblingFileOutcome.SizeMismatch)
            return
        }

        onBytes(chunk.data.value.size.bytes)

        if (file.writer.storedBytes() >= expected.totalSize) complete(file, expected)
    }

    private fun complete(file: IncomingFile, expected: ExpectedFile) {
        try {
            file.writer.finish(expected.totalSize, expected.fileHash.value)
            resolve(file, SiblingFileOutcome.Completed)
        } catch (e: SyncFileWriterException.HashMismatch) {
            Timber.w(e, "SyncFileRequester: a file from $peerLogId does not match its hash")
            resolve(file, SiblingFileOutcome.HashMismatch)
        } catch (e: IOException) {
            Timber.e(e, "SyncFileRequester: failed to finish a file from $peerLogId")
            resolve(file, SiblingFileOutcome.SizeMismatch)
        }
    }

    private fun resolve(file: IncomingFile, outcome: SiblingFileOutcome) {
        if (file.outcome != null) return

        file.writer.close()
        file.outcome = outcome
    }

    private fun nextRequestId(): SyncFileRequestId = lastRequestId.getAndIncrement().toUInt()
}
