package io.paritytech.polkadotapp.feature_products_impl.data.repository

import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductRoomFooter
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.truapi.ChatRoomFooterKind
import uniffi.truapi.ChatRoomFooterWrite
import uniffi.truapi.ProductId
import uniffi.truapi.chatRoomFooterWrite
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject

/**
 * The footer each product room shows. The core's chat room rules say which footers are stored: a room without one
 * shows the text input.
 *
 * One instance serves every chat extension and the chat menu, so a removed room drops its footer from what the open
 * chat shows as well as from storage.
 */
interface ProductRoomFooterRepository {
    fun observeFooter(productId: ProductId, room: ProductChatIdParameter): Flow<ProductRoomFooter>

    suspend fun setFooter(productId: ProductId, room: ProductChatIdParameter, footer: ProductRoomFooter)

    /** A room created later under the same id starts with the text input, as any new room does. */
    suspend fun removeRoom(productId: ProductId, room: ProductChatIdParameter)
}

class RealProductRoomFooterRepository @Inject constructor(
    private val storage: ProductRoomFooterStorage,
) : ProductRoomFooterRepository {
    private val footers = ConcurrentHashMap<ProductId, MutableStateFlow<Map<ProductChatIdParameter, ProductRoomFooter>>>()
    private val writeLock = Mutex()

    override fun observeFooter(productId: ProductId, room: ProductChatIdParameter): Flow<ProductRoomFooter> =
        footersOf(productId).map { rooms -> rooms[room] ?: ProductRoomFooter.TextInput }.distinctUntilChanged()

    override suspend fun setFooter(productId: ProductId, room: ProductChatIdParameter, footer: ProductRoomFooter) {
        writeLock.withLock {
            val updated = footersOf(productId).updateAndGet { rooms ->
                when (chatRoomFooterWrite(footer.kind())) {
                    ChatRoomFooterWrite.CLEAR -> rooms - room
                    ChatRoomFooterWrite.STORE -> rooms + (room to footer)
                }
            }
            storage.write(productId, updated)
        }
    }

    override suspend fun removeRoom(productId: ProductId, room: ProductChatIdParameter) =
        setFooter(productId, room, ProductRoomFooter.TextInput)

    private fun ProductRoomFooter.kind(): ChatRoomFooterKind = when (this) {
        ProductRoomFooter.TextInput -> ChatRoomFooterKind.TEXT_INPUT
        ProductRoomFooter.Empty -> ChatRoomFooterKind.EMPTY
        is ProductRoomFooter.Card -> ChatRoomFooterKind.CARD
    }

    private fun footersOf(productId: ProductId) =
        footers.computeIfAbsent(productId) { MutableStateFlow(storage.read(it)) }
}
