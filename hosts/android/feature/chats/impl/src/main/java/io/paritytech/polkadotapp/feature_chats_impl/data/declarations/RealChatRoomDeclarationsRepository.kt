package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.paritytech.polkadotapp.database.dao.ChatRoomDeclarationsDao
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatRoomDeclarationsRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MatchRendererCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.toLocal
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import javax.inject.Inject

/**
 * Writes what the products declare for their rooms, as the bytes that the core's chat room rules make. The chat engine
 * is the only writer.
 */
interface ChatRoomDeclarationsWriter {
    /** The bytes of the configuration that the room reads now. Null when it declares none. */
    suspend fun storedConfig(chatId: ChatId): ByteArray?

    /** Stores [config] and moves the configuration generation on by one. */
    suspend fun setConfig(chatId: ChatId, config: ByteArray)

    suspend fun setMetadata(chatId: ChatId, metadata: ChatRoomMetadataModel)

    suspend fun setPreview(chatId: ChatId, preview: ByteArray)

    suspend fun clearPreview(chatId: ChatId)

    suspend fun delete(chatId: ChatId)

    /** Runs [action] in one database transaction, also for the writes of the other chat stores. */
    suspend fun <R> withTransaction(action: suspend () -> R): R
}

class RealChatRoomDeclarationsRepository @Inject constructor(
    private val dao: ChatRoomDeclarationsDao,
    private val extensionRegistry: ChatExtensionRegistry,
) : ChatRoomDeclarationsRepository, ChatRoomDeclarationsWriter {
    override fun observe(chatId: ChatId): Flow<ChatRoomDeclarations?> =
        dao.observe(chatId.toLocal()).map { it?.toDomain(contentDecoder()) }.distinctUntilChanged()

    override suspend fun get(chatId: ChatId): ChatRoomDeclarations? = dao.get(chatId.toLocal())?.toDomain(contentDecoder())

    override suspend fun storedConfig(chatId: ChatId): ByteArray? = dao.get(chatId.toLocal())?.config

    override suspend fun setConfig(chatId: ChatId, config: ByteArray) = dao.setConfig(chatId.toLocal(), config)

    override suspend fun setMetadata(chatId: ChatId, metadata: ChatRoomMetadataModel) =
        dao.setMetadata(chatId.toLocal(), metadata.description, metadata.placeholder)

    override suspend fun setPreview(chatId: ChatId, preview: ByteArray) = dao.setPreview(chatId.toLocal(), preview)

    override suspend fun clearPreview(chatId: ChatId) = dao.clearPreview(chatId.toLocal())

    override suspend fun delete(chatId: ChatId) = dao.delete(chatId.toLocal())

    override suspend fun <R> withTransaction(action: suspend () -> R): R {
        var result: R? = null
        dao.withTransaction { result = action() }

        @Suppress("UNCHECKED_CAST")
        return result as R
    }

    private suspend fun contentDecoder(): CustomContentDecoder = MatchRendererCustomContentDecoder(
        extensionRegistry.getAllExtensions().flatMap { it.customMessageRenderers() }.associateBy { it.id },
    )
}
