package io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFile
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileAvailabilityScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileChunkScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileHeaderScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileReferenceScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileRequestItemScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileUnavailableReasonScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FileUnavailableScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FilesAvailabilityRequestScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FilesAvailabilityResponseScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.FilesRequestScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.MessageAttachmentIdScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncFileMessageScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.FileAvailability
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.RequestedFile
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileMessage

fun SyncFileMessage.toScale(): SyncFileMessageScale = when (this) {
    is SyncFileMessage.FilesRequest -> SyncFileMessageScale.FilesRequest(
        FilesRequestScale(requestId, files.map { FileRequestItemScale(it.file.toScale(), it.offset.toScale()) })
    )

    is SyncFileMessage.CancelFilesRequest -> SyncFileMessageScale.CancelFilesRequest(requestId)

    is SyncFileMessage.AvailabilityRequest -> SyncFileMessageScale.AvailabilityRequest(
        FilesAvailabilityRequestScale(requestId, files.map { it.toScale() })
    )

    is SyncFileMessage.AvailabilityResponse -> SyncFileMessageScale.AvailabilityResponse(
        FilesAvailabilityResponseScale(requestId, availability.map { it.toScale() })
    )

    is SyncFileMessage.FilesResponse.Header -> SyncFileMessageScale.Header(
        FileHeaderScale(requestId, fileIndex.toUInt(), totalSize.toScale(), fileHash.value)
    )

    is SyncFileMessage.FilesResponse.Chunk -> SyncFileMessageScale.Chunk(
        FileChunkScale(requestId, fileIndex.toUInt(), offset.toScale(), data.value)
    )

    is SyncFileMessage.FilesResponse.Unavailable -> SyncFileMessageScale.Unavailable(
        FileUnavailableScale(requestId, fileIndex.toUInt(), reason.toScale())
    )

    is SyncFileMessage.FilesResponse.Completed -> SyncFileMessageScale.Completed(requestId)
}

fun SyncFileMessageScale.toDomain(): SyncFileMessage = when (this) {
    is SyncFileMessageScale.FilesRequest -> SyncFileMessage.FilesRequest(
        requestId = request.requestId,
        files = request.files.map { RequestedFile(it.file.toDomain(), it.offset.toInformationSize()) },
    )

    is SyncFileMessageScale.CancelFilesRequest -> SyncFileMessage.CancelFilesRequest(requestId)

    is SyncFileMessageScale.AvailabilityRequest -> SyncFileMessage.AvailabilityRequest(
        requestId = request.requestId,
        files = request.files.map { it.toDomain() },
    )

    is SyncFileMessageScale.AvailabilityResponse -> SyncFileMessage.AvailabilityResponse(
        requestId = response.requestId,
        availability = response.availability.map { it.toDomain() },
    )

    is SyncFileMessageScale.Header -> SyncFileMessage.FilesResponse.Header(
        requestId = header.requestId,
        fileIndex = header.fileIndex.toInt(),
        totalSize = header.totalSize.toInformationSize(),
        fileHash = header.fileHash.toDataByteArray(),
    )

    is SyncFileMessageScale.Chunk -> SyncFileMessage.FilesResponse.Chunk(
        requestId = chunk.requestId,
        fileIndex = chunk.fileIndex.toInt(),
        offset = chunk.offset.toInformationSize(),
        data = chunk.data.toDataByteArray(),
    )

    is SyncFileMessageScale.Unavailable -> SyncFileMessage.FilesResponse.Unavailable(
        requestId = unavailable.requestId,
        fileIndex = unavailable.fileIndex.toInt(),
        reason = unavailable.reason.toDomain(),
    )

    is SyncFileMessageScale.Completed -> SyncFileMessage.FilesResponse.Completed(requestId)
}

private fun SiblingFile.toScale(): FileReferenceScale = when (this) {
    is SiblingFile.MessageAttachment -> FileReferenceScale.MessageAttachment(
        MessageAttachmentIdScale(messageId = messageId, identifier = identifier.value)
    )
}

private fun FileReferenceScale.toDomain(): SiblingFile = when (this) {
    is FileReferenceScale.MessageAttachment -> SiblingFile.MessageAttachment(
        messageId = attachment.messageId,
        identifier = attachment.identifier.toDataByteArray(),
    )
}

private fun FileAvailability.toScale(): FileAvailabilityScale = when (this) {
    is FileAvailability.Available -> FileAvailabilityScale.Available(totalSize.toScale())
    is FileAvailability.Unavailable -> FileAvailabilityScale.Unavailable(reason.toScale())
}

private fun FileAvailabilityScale.toDomain(): FileAvailability = when (this) {
    is FileAvailabilityScale.Available -> FileAvailability.Available(totalSize.toInformationSize())
    is FileAvailabilityScale.Unavailable -> FileAvailability.Unavailable(reason.toDomain())
}

private fun SiblingFileOutcome.Unavailable.Reason.toScale(): FileUnavailableReasonScale = when (this) {
    SiblingFileOutcome.Unavailable.Reason.NOT_STORED -> FileUnavailableReasonScale.NOT_STORED
    SiblingFileOutcome.Unavailable.Reason.DOWNLOADING -> FileUnavailableReasonScale.DOWNLOADING
}

private fun FileUnavailableReasonScale.toDomain(): SiblingFileOutcome.Unavailable.Reason = when (this) {
    FileUnavailableReasonScale.NOT_STORED -> SiblingFileOutcome.Unavailable.Reason.NOT_STORED
    FileUnavailableReasonScale.DOWNLOADING -> SiblingFileOutcome.Unavailable.Reason.DOWNLOADING
}

private fun InformationSize.toScale(): ULong = inWholeBytes.toULong()

private fun ULong.toInformationSize(): InformationSize = toLong().bytes
