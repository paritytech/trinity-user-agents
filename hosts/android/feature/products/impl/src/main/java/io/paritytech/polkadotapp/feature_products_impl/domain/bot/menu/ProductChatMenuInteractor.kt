package io.paritytech.polkadotapp.feature_products_impl.domain.bot.menu

import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.ReadOnlyChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.toProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductIntegrationRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.product.IntegrationType
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.ProductId
import javax.inject.Inject

interface ProductChatMenuInteractor {
    suspend fun removeChat(productId: ProductId, chatId: ChatId): Result<Unit>
}

class RealProductChatMenuInteractor @Inject constructor(
    private val deleteRoomUseCase: DeleteRoomUseCase,
    private val chatRoomRepository: ReadOnlyChatRoomRepository,
    private val productIntegrationRepository: ProductIntegrationRepository,
    private val chatStoreAccess: ProductChatStoreAccess,
) : ProductChatMenuInteractor {
    override suspend fun removeChat(productId: ProductId, chatId: ChatId): Result<Unit> {
        return runCatching {
            val roomRef = chatId.toProductRoomRef()
            val store = chatStoreAccess.awaitStore()
            val ownership = roomRef?.let { chatStoreAccess.legacyRoomOwnership(it.productId, it.roomId) }
            if (ownership == LegacyRoomOwnership.BLOCKED || ownership == LegacyRoomOwnership.PENDING) {
                throw IllegalStateException("Product room history is read-only")
            }
            val rustOwned = roomRef != null && store != null
            if (rustOwned) {
                // The room lives in the Rust SQLite file, so its delete and the remaining-room
                // read run outside the Room transaction; the integration check stays native.
                deleteAndMaybeUninstall(productId, chatId)
            } else {
                productIntegrationRepository.withTransaction {
                    deleteAndMaybeUninstall(productId, chatId)
                }
            }
        }
    }

    private suspend fun deleteAndMaybeUninstall(productId: ProductId, chatId: ChatId) {
        deleteRoomUseCase.invoke(chatId)

        // The integration keeps the product's worker driving its other rooms. With none left
        // it would only boot to recreate the room the user just removed.
        val remainingRooms = chatRoomRepository.getRoomsByExtension(productId.toChatExtensionId())
        if (remainingRooms.isEmpty()) {
            productIntegrationRepository.uninstall(productId, IntegrationType.Chat)
        }
    }
}
