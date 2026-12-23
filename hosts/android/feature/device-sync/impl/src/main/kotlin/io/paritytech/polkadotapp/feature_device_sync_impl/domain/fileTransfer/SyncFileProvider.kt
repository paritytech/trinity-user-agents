package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.requireNotNull
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.common.utils.sha256
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome
import io.paritytech.polkadotapp.feature_device_sync_impl.data.fileTransfer.SyncFileMessageTransport
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import timber.log.Timber
import java.io.IOException
import java.io.InputStream

class SyncFileProvider(
    private val transport: SyncFileMessageTransport,
    private val locator: SyncFileLocator,
    private val peerLogId: String,
    private val scope: CoroutineScope,
) {
    private companion object {
        val CHUNK_PAYLOAD_SIZE = 60.kilobytes
    }

    private val mutex = Mutex()
    private val pendingRequests = ArrayDeque<SyncFileMessage.FilesRequest>()
    private val cancelledRequestIds = mutableSetOf<SyncFileRequestId>()
    private var currentRequestId: SyncFileRequestId? = null
    private var servingJob: Job? = null

    suspend fun handle(request: SyncFileMessage.FilesRequest) {
        mutex.withLock {
            pendingRequests.addLast(request)
            if (servingJob == null) servingJob = scope.launch { servePendingRequests() }
        }
    }

    suspend fun handle(request: SyncFileMessage.AvailabilityRequest) {
        val availability = request.files.map { file ->
            when (val location = locator.locate(file)) {
                is SyncFileLocation.Stored -> FileAvailability.Available(location.size)
                is SyncFileLocation.Unavailable -> FileAvailability.Unavailable(location.reason)
            }
        }

        transport.sendCatching(SyncFileMessage.AvailabilityResponse(request.requestId, availability))
            .logFailure("SyncFileProvider: failed to answer availability request ${request.requestId} from $peerLogId")
    }

    suspend fun cancel(requestId: SyncFileRequestId) {
        val droppedPending = mutex.withLock {
            if (currentRequestId == requestId) {
                cancelledRequestIds.add(requestId)
                false
            } else {
                pendingRequests.removeAll { it.requestId == requestId }
            }
        }

        if (droppedPending) {
            transport.sendCatching(SyncFileMessage.FilesResponse.Completed(requestId))
                .logFailure("SyncFileProvider: failed to complete cancelled request $requestId from $peerLogId")
        }
    }

    private suspend fun servePendingRequests() {
        while (true) {
            val request = mutex.withLock { takeNextRequest() } ?: return

            runCancellableCatching { serve(request) }
                .onFailure { mutex.withLock { pendingRequests.clear() } }
                .logFailure("SyncFileProvider: request ${request.requestId} from $peerLogId aborted")

            mutex.withLock {
                currentRequestId = null
                cancelledRequestIds.remove(request.requestId)
            }
        }
    }

    private fun takeNextRequest(): SyncFileMessage.FilesRequest? {
        val next = pendingRequests.removeFirstOrNull()
        currentRequestId = next?.requestId
        if (next == null) servingJob = null
        return next
    }

    private suspend fun serve(request: SyncFileMessage.FilesRequest) {
        Timber.i("SyncFileProvider: serving request ${request.requestId} with ${request.files.size} files to $peerLogId")

        for ((index, item) in request.files.withIndex()) {
            if (isCancelled(request.requestId)) break
            serve(item, fileIndex = index, requestId = request.requestId)
        }

        transport.send(SyncFileMessage.FilesResponse.Completed(request.requestId))
    }

    private suspend fun serve(item: RequestedFile, fileIndex: Int, requestId: SyncFileRequestId) {
        when (val location = locator.locate(item.file)) {
            is SyncFileLocation.Unavailable -> sendUnavailable(location.reason, fileIndex, requestId)

            is SyncFileLocation.Stored -> fileHashOf(location)
                .logFailure("SyncFileProvider: failed to hash file $fileIndex of request $requestId from $peerLogId")
                .fold(
                    onSuccess = { fileHash -> serveStored(location, fileHash, item.offset, fileIndex, requestId) },
                    onFailure = { sendUnavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED, fileIndex, requestId) },
                )
        }
    }

    private suspend fun serveStored(
        file: SyncFileLocation.Stored,
        fileHash: DataByteArray,
        from: InformationSize,
        fileIndex: Int,
        requestId: SyncFileRequestId,
    ) {
        if (isCancelled(requestId)) return

        transport.send(SyncFileMessage.FilesResponse.Header(requestId, fileIndex, file.size, fileHash))

        val isComplete = streamChunks(file, from, fileIndex, requestId)
        if (!isComplete && !isCancelled(requestId)) {
            sendUnavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED, fileIndex, requestId)
        }
    }

    private fun fileHashOf(file: SyncFileLocation.Stored): Result<DataByteArray> {
        return runCatching { file.open() }
            .requireNotNull { IOException("The stored file could not be opened") }
            .mapCatching { stream -> stream.use { it.sha256() }.toDataByteArray() }
    }

    private suspend fun streamChunks(
        file: SyncFileLocation.Stored,
        from: InformationSize,
        fileIndex: Int,
        requestId: SyncFileRequestId,
    ): Boolean {
        if (from >= file.size) return true

        val input = runCatching { file.open() }.getOrNull() ?: return false

        return input.use { stream ->
            if (!runCatching { stream.skipExactly(from.inWholeBytes) }.getOrDefault(false)) return@use false

            val buffer = ByteArray(CHUNK_PAYLOAD_SIZE.inWholeBytes.toInt())
            var offset = from

            while (offset < file.size) {
                if (isCancelled(requestId)) return@use false

                val length = minOf(buffer.size.toLong(), (file.size - offset).inWholeBytes).toInt()
                val read = runCatching { stream.readUpTo(buffer, length) }.getOrDefault(0)
                if (read == 0) return@use false

                val data = buffer.copyOf(read).toDataByteArray()
                transport.send(SyncFileMessage.FilesResponse.Chunk(requestId, fileIndex, offset, data))
                offset += read.bytes
            }

            true
        }
    }

    private suspend fun sendUnavailable(reason: SiblingFileOutcome.Unavailable.Reason, fileIndex: Int, requestId: SyncFileRequestId) {
        transport.send(SyncFileMessage.FilesResponse.Unavailable(requestId, fileIndex, reason))
    }

    private suspend fun isCancelled(requestId: SyncFileRequestId): Boolean = mutex.withLock { requestId in cancelledRequestIds }

    private fun InputStream.skipExactly(count: Long): Boolean {
        var remaining = count
        while (remaining > 0) {
            val skipped = skip(remaining)
            if (skipped > 0) {
                remaining -= skipped
            } else {
                if (read() < 0) return false
                remaining--
            }
        }
        return true
    }

    private fun InputStream.readUpTo(buffer: ByteArray, length: Int): Int {
        var total = 0
        while (total < length) {
            val read = read(buffer, total, length - total)
            if (read < 0) break
            total += read
        }
        return total
    }
}
