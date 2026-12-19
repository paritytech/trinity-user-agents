package io.paritytech.polkadotapp.feature_products_impl.domain.bot.menu

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.ReadOnlyChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.DeleteRoomUseCase
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductIntegrationRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.product.IntegrationType
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import java.io.File

class RealProductChatMenuInteractorTest {
    private val productId = ProductId.parse("jollity.dot").getOrThrow()
    private val extensionId = productId.toChatExtensionId()
    private val removedRoom = ChatId.forExtensionRoom(extensionId, "game-1")
    private val otherRoom = ChatId.forExtensionRoom(extensionId, "game-2")

    private val deleteRoomUseCase = mockk<DeleteRoomUseCase>()
    private val chatRoomRepository = mockk<ReadOnlyChatRoomRepository>()
    private val integrationRepository = mockk<ProductIntegrationRepository>()
    private val store = mockk<NativeChatStore>()
    private var storeAvailable = false
    private var legacyOwnership: LegacyRoomOwnership? = null

    private val chatStoreAccess = object : ProductChatStoreAccess {
        override fun chatDatabaseFile(): File = File("/tmp/chat.sqlite3")
        override suspend fun awaitStore(): NativeChatStore? = store.takeIf { storeAvailable }
        override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership? = legacyOwnership
    }

    private val interactor = RealProductChatMenuInteractor(
        deleteRoomUseCase, chatRoomRepository, integrationRepository, chatStoreAccess,
    )

    private var inTransaction = false
    private val calls = mutableListOf<Pair<String, Boolean>>()

    init {
        coEvery { integrationRepository.withTransaction<Unit>(any()) } coAnswers {
            inTransaction = true
            try {
                firstArg<suspend () -> Unit>().invoke()
            } finally {
                inTransaction = false
            }
        }
        coEvery { deleteRoomUseCase.invoke(removedRoom) } coAnswers { calls += "deleteRoom" to inTransaction }
        coEvery { integrationRepository.uninstall(productId, IntegrationType.Chat) } coAnswers {
            calls += "uninstall" to inTransaction
        }
    }

    @Test
    fun `removing one of several rooms keeps the product in chats`() = runTest {
        coEvery { chatRoomRepository.getRoomsByExtension(extensionId) } coAnswers {
            calls += "getRooms" to inTransaction
            listOf(otherRoom)
        }

        assertTrue(interactor.removeChat(productId, removedRoom).isSuccess)

        assertEquals(listOf("deleteRoom" to true, "getRooms" to true), calls)
    }

    /**
     * A native room's check and both writes share one Room transaction: an integration left
     * without rooms would boot the product's worker only to recreate the room the user removed.
     */
    @Test
    fun `removing the last native room also removes the product from chats in the same transaction`() = runTest {
        coEvery { chatRoomRepository.getRoomsByExtension(extensionId) } coAnswers {
            calls += "getRooms" to inTransaction
            emptyList()
        }

        assertTrue(interactor.removeChat(productId, removedRoom).isSuccess)

        assertEquals(listOf("deleteRoom" to true, "getRooms" to true, "uninstall" to true), calls)
    }

    @Test
    fun `removing a read-only legacy room is refused and changes nothing`() = runTest {
        legacyOwnership = LegacyRoomOwnership.BLOCKED

        assertFalse(interactor.removeChat(productId, removedRoom).isSuccess)
        assertEquals(emptyList<Pair<String, Boolean>>(), calls)

        legacyOwnership = LegacyRoomOwnership.PENDING
        assertFalse(interactor.removeChat(productId, removedRoom).isSuccess)
        assertEquals(emptyList<Pair<String, Boolean>>(), calls)
    }

    @Test
    fun `removing a Rust-owned room keeps its store FFI calls outside the Room transaction`() = runTest {
        storeAvailable = true
        coEvery { chatRoomRepository.getRoomsByExtension(extensionId) } coAnswers {
            calls += "getRooms" to inTransaction
            emptyList()
        }

        assertTrue(interactor.removeChat(productId, removedRoom).isSuccess)

        assertEquals(listOf("deleteRoom" to false, "getRooms" to false, "uninstall" to false), calls)
    }
}
