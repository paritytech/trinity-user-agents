package io.paritytech.polkadotapp.feature_products_impl.domain.bot.menu

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.ReadOnlyChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_products_api.model.productRoomId
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductIntegrationRepository
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRoomFooterRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.product.IntegrationType
import uniffi.truapi.ProductId
import javax.inject.Inject

interface ProductChatMenuInteractor {
    suspend fun removeChat(productId: ProductId, chatId: ChatId): Result<Unit>
}

class RealProductChatMenuInteractor @Inject constructor(
    private val deleteRoomUseCase: DeleteRoomUseCase,
    private val chatRoomRepository: ReadOnlyChatRoomRepository,
    private val productIntegrationRepository: ProductIntegrationRepository,
    private val roomFooterRepository: ProductRoomFooterRepository,
) : ProductChatMenuInteractor {
    override suspend fun removeChat(productId: ProductId, chatId: ChatId): Result<Unit> {
        val extensionId = productId.toChatExtensionId()
        val room = chatId.productRoomId(extensionId)
        return runCancellableCatching {
            if (room == null) {
                remove(productId, chatId)
            } else {
                roomFooterRepository.withRoom(productId, room) {
                    remove(productId, chatId)
                    roomFooterRepository.clearIfRoomGone(productId, room) { chatId in chatRoomRepository.getRoomsByExtension(extensionId) }
                }
            }
        }
    }

    private suspend fun remove(productId: ProductId, chatId: ChatId) {
        productIntegrationRepository.withTransaction {
            deleteRoomUseCase.invoke(chatId)

            // The integration keeps the product's worker driving its other rooms. With none left
            // it would only boot to recreate the room the user just removed, so the check and the
            // uninstall share the room's transaction.
            val remainingRooms = chatRoomRepository.getRoomsByExtension(productId.toChatExtensionId())
            if (remainingRooms.isEmpty()) {
                productIntegrationRepository.uninstall(productId, IntegrationType.Chat)
            }
        }
    }
}
