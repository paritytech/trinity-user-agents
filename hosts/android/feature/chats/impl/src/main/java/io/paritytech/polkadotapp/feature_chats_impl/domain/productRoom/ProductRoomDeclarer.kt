package io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatRoomDeclarationsRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomResult
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnsupportedChatRoomConfigException
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_chats_impl.data.declarations.ChatRoomDeclarationsWriter
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatRoomRepository
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomConfigDecision
import uniffi.truapi.ChatRoomDeleteDecision
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.decideChatRoomConfig
import uniffi.truapi.decideChatRoomDelete
import uniffi.truapi.encodeChatRoomPreview
import javax.inject.Inject

/**
 * Applies what an extension declares for one of its rooms (Chat Extension v2). The core's chat room rules decide the
 * configuration and the deletion of a room and encode the stored bytes; each change reads, decides and writes in one
 * database transaction.
 */
class ProductRoomDeclarer @Inject constructor(
    private val chatRoomRepository: ChatRoomRepository,
    private val chatMessageRepository: ChatMessageRepository,
    private val declarationsRepository: ChatRoomDeclarationsRepository,
    private val declarationsWriter: ChatRoomDeclarationsWriter,
    private val deleteRoomUseCase: DeleteRoomUseCase,
) {
    suspend fun declarations(extensionId: ChatExtensionId, chatId: ChatId): ChatRoomDeclarations? =
        if (chatId.isExtensionChat(extensionId)) declarationsRepository.get(chatId) else null

    /**
     * Creates the room, or renames an existing one, and applies [config] in one transaction. A configuration that the
     * rules refuse rolls the room back and fails with [UnsupportedChatRoomConfigException].
     */
    suspend fun createRoom(extensionId: ChatExtensionId, request: CreateRoomRequest, config: ChatRoomConfig): Result<CreateRoomResult> =
        runCancellableCatching {
            declarationsWriter.withTransaction {
                if (!request.chatId.isExtensionChat(extensionId)) throw UnknownChatRoomException()
                val created = chatRoomRepository.createRoom(request)
                // A product registers its room on every start, and a later version may rename it or change its icon.
                if (created.status == CreateRoomStatus.Exists) {
                    chatRoomRepository.updateRoomMetadata(request.chatId, RoomMetadata(request.name, request.icon))
                }
                applyConfig(request.chatId, config)
                created
            }
        }

    private suspend fun applyConfig(chatId: ChatId, config: ChatRoomConfig) {
        when (val decision = decideChatRoomConfig(declarationsWriter.storedConfig(chatId), config, ProductRoomRules.support, ProductRoomRules.layout)) {
            ChatRoomConfigDecision.Unsupported -> throw UnsupportedChatRoomConfigException()
            ChatRoomConfigDecision.Unchanged -> Unit
            is ChatRoomConfigDecision.Store -> {
                // The messages of one store mode mean nothing in the other one, so they go with the change.
                if (decision.discardHistory) {
                    chatMessageRepository.deleteAllChatMessages(chatId)
                    declarationsWriter.clearPreview(chatId)
                }
                declarationsWriter.setConfig(chatId, decision.config)
            }
        }
    }

    suspend fun setMetadata(
        extensionId: ChatExtensionId,
        chatId: ChatId,
        name: String,
        iconChange: RoomIconChange?,
        metadata: ChatRoomMetadataModel,
    ): Result<Unit> = declare(extensionId, chatId) {
        if (iconChange == null) {
            chatRoomRepository.renameRoom(chatId, name)
        } else {
            chatRoomRepository.updateRoomMetadata(chatId, RoomMetadata(name, iconChange.icon))
        }
        declarationsWriter.setMetadata(chatId, metadata)
    }

    suspend fun setPreview(extensionId: ChatExtensionId, chatId: ChatId, preview: ChatRoomPreview): Result<Unit> =
        declare(extensionId, chatId) { declarationsWriter.setPreview(chatId, encodeChatRoomPreview(preview, ProductRoomRules.layout)) }

    /** Removes the room with its messages and declarations. A room of another extension, or none, changes nothing. */
    suspend fun deleteRoom(extensionId: ChatExtensionId, chatId: ChatId): Result<ChatRoomDeleteDecision> = runCancellableCatching {
        declarationsWriter.withTransaction {
            val hostedByProduct = chatId.isExtensionChat(extensionId) && chatRoomRepository.roomExists(chatId)
            decideChatRoomDelete(hostedByProduct).also { decision ->
                if (decision == ChatRoomDeleteDecision.DELETE) deleteRoomUseCase.invoke(chatId)
            }
        }
    }

    /**
     * Stores a message of the extension in its room, in one transaction with the check that the room exists, so a
     * message cannot land in a room that a delete removed. [store] tells whether it stored the message.
     */
    suspend fun postMessage(extensionId: ChatExtensionId, message: ChatMessage, store: suspend (ChatMessage) -> Boolean): Result<Boolean> =
        declare(extensionId, message.chatId) { store(message) }

    private suspend fun <R> declare(extensionId: ChatExtensionId, chatId: ChatId, write: suspend () -> R): Result<R> =
        runCancellableCatching {
            declarationsWriter.withTransaction {
                if (!chatId.isExtensionChat(extensionId) || !chatRoomRepository.roomExists(chatId)) throw UnknownChatRoomException()
                write()
            }
        }
}
