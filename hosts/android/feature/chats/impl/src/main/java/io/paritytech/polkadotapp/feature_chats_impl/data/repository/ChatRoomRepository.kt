package io.paritytech.polkadotapp.feature_chats_impl.data.repository

import io.paritytech.polkadotapp.common.utils.mapList
import io.paritytech.polkadotapp.database.dao.ChatRoomDao
import io.paritytech.polkadotapp.database.dao.ChatRoomDao.ChatRoomSummaryLocal
import io.paritytech.polkadotapp.database.model.ChatRoomLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.ReadOnlyChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomResult
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productIdFromChatExtensionId
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.toLocal
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import javax.inject.Inject

interface ChatRoomRepository : ReadOnlyChatRoomRepository {
    suspend fun createRoom(request: CreateRoomRequest): CreateRoomResult

    suspend fun createRoomIfNotExists(chatId: ChatId)

    suspend fun deleteRoom(chatId: ChatId)

    suspend fun updateRoomMetadata(chatId: ChatId, metadata: RoomMetadata)

    fun observeRoomMetadata(chatId: ChatId): Flow<RoomMetadata>

    fun subscribeChatSummaries(): Flow<List<ChatRoomSummaryLocal>>
}

class RealChatRoomRepository @Inject constructor(
    private val chatRoomDao: ChatRoomDao,
    private val rustProductChatReader: RustProductChatReader,
) : ChatRoomRepository {
    override suspend fun createRoom(request: CreateRoomRequest): CreateRoomResult {
        if (rustProductChatReader.ref(request.chatId) != null) {
            throw IllegalStateException("Product rooms are created by the Rust chat store")
        }
        checkNotReadOnlyProductRoom(request.chatId)
        val existing = chatRoomDao.getRoom(request.chatId.toLocal())
        if (existing != null) {
            return CreateRoomResult(request.chatId, CreateRoomStatus.Exists)
        }

        val room = ChatRoomLocal(
            id = request.chatId.toLocal(),
            createdAt = System.currentTimeMillis(),
            name = request.name,
            icon = request.icon
        )
        chatRoomDao.insert(room)
        return CreateRoomResult(request.chatId, CreateRoomStatus.New)
    }

    override suspend fun createRoomIfNotExists(chatId: ChatId) {
        if (rustProductChatReader.ref(chatId) != null) return
        if (rustProductChatReader.isReadOnlyRoom(chatId)) return
        val room = ChatRoomLocal(
            id = chatId.toLocal(),
            createdAt = System.currentTimeMillis(),
            name = null,
            icon = null
        )
        chatRoomDao.insert(room) // IGNORE on conflict
    }

    override suspend fun deleteRoom(chatId: ChatId) {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            rustProductChatReader.deleteRoom(roomRef)
            return
        }
        checkNotReadOnlyProductRoom(chatId)
        chatRoomDao.delete(chatId.toLocal())
    }

    override suspend fun updateRoomMetadata(chatId: ChatId, metadata: RoomMetadata) {
        if (rustProductChatReader.ref(chatId) != null) {
            throw IllegalStateException("Product room metadata is served by the Rust chat store")
        }
        checkNotReadOnlyProductRoom(chatId)
        chatRoomDao.updateMetadata(chatId.toLocal(), metadata.name, metadata.icon)
    }

    private fun checkNotReadOnlyProductRoom(chatId: ChatId) {
        if (rustProductChatReader.isReadOnlyRoom(chatId)) {
            throw IllegalStateException("Product room history is read-only")
        }
    }

    override suspend fun getRoomMetadata(chatId: ChatId): RoomMetadata {
        if (rustProductChatReader.ref(chatId) != null) {
            return rustProductChatReader.metadata(chatId)
        }
        val room = chatRoomDao.getRoom(chatId.toLocal())
        return RoomMetadata(name = room?.name, icon = room?.icon)
    }

    override fun observeRoomMetadata(chatId: ChatId): Flow<RoomMetadata> = flow {
        val roomRef = rustProductChatReader.ref(chatId)
        if (roomRef != null) {
            emitAll(rustProductChatReader.metadataFlow(roomRef))
        } else {
            emit(getRoomMetadata(chatId))
        }
    }

    override fun subscribeChatSummaries(): Flow<List<ChatRoomSummaryLocal>> {
        return chatRoomDao.subscribeChatSummaries().map { summaries ->
            summaries.filterNot { summary ->
                rustProductChatReader.ref(ChatId.fromRawValue(summary.chatId)) != null
            }
        }
    }

    override suspend fun getRoomsByExtension(extensionId: ChatExtensionId): List<ChatId> {
        val prefix = ChatId.extensionPrefixBytes(extensionId).decodeToString()
        val nativeRooms = chatRoomDao.getRoomsByPrefix(prefix).map { ChatId.fromRawValue(it.id) }
        val productId = productIdFromChatExtensionId(extensionId) ?: return nativeRooms
        val fallbackNative = nativeRooms.filter { it.isExtensionChat(extensionId) && rustProductChatReader.ref(it) == null }
        val rustRooms = rustProductChatReader.roomIds(extensionId, productId)
        return (rustRooms + fallbackNative).distinct()
    }

    override fun subscribeRoomsByExtension(extensionId: ChatExtensionId): Flow<List<ChatId>> {
        val prefix = ChatId.extensionPrefixBytes(extensionId).decodeToString()
        val nativeFlow = chatRoomDao.subscribeRoomsByPrefix(prefix)
            .mapList { ChatId.fromRawValue(it.id) }
        val productId = productIdFromChatExtensionId(extensionId) ?: return nativeFlow
        return combine(nativeFlow, rustProductChatReader.roomIdsFlow(extensionId, productId)) { nativeRooms, rustRooms ->
            val fallbackNative = nativeRooms.filter { it.isExtensionChat(extensionId) && rustProductChatReader.ref(it) == null }
            (rustRooms + fallbackNative).distinct()
        }
    }
}
