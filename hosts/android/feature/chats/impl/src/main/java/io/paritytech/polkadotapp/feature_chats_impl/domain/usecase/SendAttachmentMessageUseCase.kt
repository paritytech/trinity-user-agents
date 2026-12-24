package io.paritytech.polkadotapp.feature_chats_impl.domain.usecase

import android.net.Uri
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Attachment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_impl.data.AttachmentMetaBuilder
import io.paritytech.polkadotapp.feature_chats_impl.data.hop.HopNodeUrlProvider
import io.paritytech.polkadotapp.feature_chats_impl.data.hop.upload.FileUploadStarter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.FileUploadRepository
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.hop.FileUpload
import io.paritytech.polkadotapp.feature_chats_impl.domain.identitySigning.IdentitySigningConsentUseCase
import javax.inject.Inject

class SendAttachmentMessageUseCase @Inject constructor(
    private val chatEngine: ChatEngine,
    private val attachmentMetaBuilder: AttachmentMetaBuilder,
    private val hopNodeUrlProvider: HopNodeUrlProvider,
    private val fileUploadRepository: FileUploadRepository,
    private val fileUploadStarter: FileUploadStarter,
    private val identitySigningConsent: IdentitySigningConsentUseCase,
) {
    // localUri must point into the app's own storage: the upload reads it long after any picker grant is gone.
    suspend operator fun invoke(
        chatId: ChatId,
        localUri: Uri,
        mimeType: String,
        fileSize: InformationSize,
        text: String?,
        replyToMessageId: ChatMessageId?,
    ): Result<Unit> = runCancellableCatching {
        identitySigningConsent.reopenIfDeclined(chatId)

        val meta = attachmentMetaBuilder.build(localUri, mimeType, fileSize)
        val nodeUrl = hopNodeUrlProvider.pickForSending()
        val attachment = Attachment.Embedded(uri = localUri, meta = meta)
        val content = ChatMessage.Content.RichText(text = text, attachments = listOf(attachment))

        val message = chatEngine.sendAttachment(
            chatId = chatId,
            content = content,
            replyToMessageId = replyToMessageId
        )

        val upload = FileUpload.new(
            messageId = message.id,
            chatId = message.chatId,
            fileUri = localUri,
            mimeType = mimeType,
            nodeUrl = nodeUrl
        )

        fileUploadRepository.addUploadToQueue(upload)

        fileUploadStarter.startUploading()
    }
}
