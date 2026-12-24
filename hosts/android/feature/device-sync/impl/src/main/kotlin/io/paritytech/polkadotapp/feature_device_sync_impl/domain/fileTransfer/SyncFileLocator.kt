package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.common.data.storage.file.ContentResolver
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.GetLocalAttachmentFileUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.GetLocalAttachmentFileUseCase.LocalAttachmentFile
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFile
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome
import java.io.InputStream
import javax.inject.Inject

sealed interface SyncFileLocation {
    class Stored(val size: InformationSize, val open: () -> InputStream?) : SyncFileLocation

    class Unavailable(val reason: SiblingFileOutcome.Unavailable.Reason) : SyncFileLocation
}

interface SyncFileLocator {
    suspend fun locate(file: SiblingFile): SyncFileLocation
}

class RealSyncFileLocator @Inject constructor(
    private val getLocalAttachmentFileUseCase: GetLocalAttachmentFileUseCase,
    private val contentResolver: ContentResolver,
) : SyncFileLocator {
    override suspend fun locate(file: SiblingFile): SyncFileLocation = when (file) {
        is SiblingFile.MessageAttachment -> locateAttachment(file)
    }

    private suspend fun locateAttachment(attachment: SiblingFile.MessageAttachment): SyncFileLocation {
        return getLocalAttachmentFileUseCase.get(attachment.messageId, attachment.identifier)
            .logFailure("SyncFileLocator: failed to look up attachment of message ${attachment.messageId}")
            .fold(
                onSuccess = ::toLocation,
                onFailure = { SyncFileLocation.Unavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED) }
            )
    }

    private fun toLocation(file: LocalAttachmentFile): SyncFileLocation = when (file) {
        is LocalAttachmentFile.Stored -> SyncFileLocation.Stored(file.size) { contentResolver.openInputStream(file.uri) }
        LocalAttachmentFile.Downloading -> SyncFileLocation.Unavailable(SiblingFileOutcome.Unavailable.Reason.DOWNLOADING)
        LocalAttachmentFile.NotStored -> SyncFileLocation.Unavailable(SiblingFileOutcome.Unavailable.Reason.NOT_STORED)
    }
}
