package io.paritytech.polkadotapp.feature_chats_impl.domain.productRoom

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatRoomDeclarationsRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomIconChange
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.UnknownChatRoomException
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

    suspend fun setConfig(extensionId: ChatExtensionId, chatId: ChatId, config: ChatRoomConfig): Result<ChatRoomConfigDecision> =
        declare(extensionId, chatId) {
            val stored = declarationsWriter.storedConfig(chatId)
            decideChatRoomConfig(stored, config, ProductRoomRules.support, ProductRoomRules.layout).also { decision ->
                if (decision is ChatRoomConfigDecision.Store) {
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

    private suspend fun <R> declare(extensionId: ChatExtensionId, chatId: ChatId, write: suspend () -> R): Result<R> =
        runCancellableCatching {
            declarationsWriter.withTransaction {
                if (!chatId.isExtensionChat(extensionId) || !chatRoomRepository.roomExists(chatId)) throw UnknownChatRoomException()
                write()
            }
        }
}
