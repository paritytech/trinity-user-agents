package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFile
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome

typealias SyncFileRequestId = UInt

sealed interface SyncFileMessage {
    class FilesRequest(val requestId: SyncFileRequestId, val files: List<RequestedFile>) : SyncFileMessage

    class CancelFilesRequest(val requestId: SyncFileRequestId) : SyncFileMessage

    class AvailabilityRequest(val requestId: SyncFileRequestId, val files: List<SiblingFile>) : SyncFileMessage

    class AvailabilityResponse(val requestId: SyncFileRequestId, val availability: List<FileAvailability>) : SyncFileMessage

    sealed interface FilesResponse : SyncFileMessage {
        val requestId: SyncFileRequestId

        class Header(
            override val requestId: SyncFileRequestId,
            val fileIndex: Int,
            val totalSize: InformationSize,
            val fileHash: DataByteArray,
        ) : FilesResponse

        class Chunk(
            override val requestId: SyncFileRequestId,
            val fileIndex: Int,
            val offset: InformationSize,
            val data: DataByteArray,
        ) : FilesResponse

        class Unavailable(
            override val requestId: SyncFileRequestId,
            val fileIndex: Int,
            val reason: SiblingFileOutcome.Unavailable.Reason,
        ) : FilesResponse

        class Completed(override val requestId: SyncFileRequestId) : FilesResponse
    }
}

class RequestedFile(val file: SiblingFile, val offset: InformationSize)

sealed interface FileAvailability {
    class Available(val totalSize: InformationSize) : FileAvailability

    class Unavailable(val reason: SiblingFileOutcome.Unavailable.Reason) : FileAvailability
}
