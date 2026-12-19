package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import android.content.Context
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductChatWorkerFactory
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.footer.ProductRoomFooterCardRenderer
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatStoreException
import uniffi.truapi.ImportedProductRoom
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatRevisionObserver
import uniffi.truapi.NativeChatRoom
import uniffi.truapi.NativeChatStore
import uniffi.truapi.NativeSubscription
import uniffi.truapi.ProductId
import uniffi.truapi.openChatStore
import java.io.File

/** The input slot of a product room reads the footer the Rust store keeps for it. */
class ProductChatExtensionFooterTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val productId = ProductId.parse("truapi-playground.dot").getOrThrow()
    private val product = Product(productId, "TrUAPI Playground", icon = null)
    private val extensionId = productChatExtensionId(productId)

    @Test
    fun `a transient footer read failure recovers without a new commit`() = runTest {
        val store = mockk<NativeChatStore>()
        every { store.observeRevisions(any()) } answers {
            firstArg<NativeChatRevisionObserver>().onRevision(1u)
            mockk<NativeSubscription>(relaxed = true)
        }
        val room = mockk<NativeChatRoom> { every { footer } returns ChatRoomFooter.TextInput }
        coEvery { store.room(productId, "lobby") } throws ChatStoreException.Database("busy") andThen room
        val extension = extension(FakeAccess(store, ownership = LegacyRoomOwnership.IMPORTED))
        val slot = extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "lobby")).first()
        assertEquals(ChatExtensionInputSlot.TextInput, slot)
    }

    @Test
    fun `a card footer in the store renders in the room input slot`() = runTest {
        val store = openChatStore(tempFolder.root.resolve("card.sqlite3").absolutePath)
        val payload = byteArrayOf(4, 5, 6)
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = "lobby",
                name = "Lobby",
                icon = null,
                footer = ChatRoomFooter.Card(ChatCustomMessage("register", payload)),
                createdAt = 1uL,
                messages = emptyList(),
            )
        )
        val extension = extension(FakeAccess(store, ownership = LegacyRoomOwnership.IMPORTED))

        val slot = extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "lobby")).first()

        val card = (slot as ChatExtensionInputSlot.Card).renderer as ProductRoomFooterCardRenderer
        assertEquals("register", card.card.messageType)
        assertTrue(card.card.payload.value.contentEquals(payload))
    }

    @Test
    fun `a room with an empty footer hides the input and a default one shows text input`() = runTest {
        val store = openChatStore(tempFolder.root.resolve("empty.sqlite3").absolutePath)
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = "empty",
                name = "Empty",
                icon = null,
                footer = ChatRoomFooter.Empty,
                createdAt = 1uL,
                messages = emptyList(),
            )
        )
        store.importProductRoom(
            ImportedProductRoom(
                productId = productId,
                roomId = "text",
                name = "Text",
                icon = null,
                footer = ChatRoomFooter.TextInput,
                createdAt = 1uL,
                messages = emptyList(),
            )
        )
        val extension = extension(FakeAccess(store, ownership = LegacyRoomOwnership.IMPORTED))

        assertEquals(
            ChatExtensionInputSlot.Hidden,
            extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "empty")).first(),
        )
        assertEquals(
            ChatExtensionInputSlot.TextInput,
            extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "text")).first(),
        )
    }

    private fun extension(access: ProductChatStoreAccess): ProductChatExtension = ProductChatExtension(
        appContext = mockk<Context>(relaxed = true),
        product = product,
        workerFactory = mockk<ProductChatWorkerFactory>(relaxed = true),
        chatSurface = BindableProductsBotApi(),
        imageResolver = mockk<ProductImageResolver>(relaxed = true),
        resolveProduct = mockk<ResolveProductUseCase>(relaxed = true),
        origin = ProductChatExtensionOrigin.InstalledByUser,
        chatStoreAccess = access,
    )

    @Test
    fun `a blocked legacy room shows read-only instead of its old footer or text input`() = runTest {
        val store = mockk<NativeChatStore>()
        val extension = extension(FakeAccess(store, ownership = LegacyRoomOwnership.BLOCKED))

        val slot = extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "lobby")).first()

        assertEquals(ChatExtensionInputSlot.ReadOnly, slot)
    }

    @Test
    fun `a pending legacy room shows read-only while it waits for retry`() = runTest {
        val store = mockk<NativeChatStore>()
        val extension = extension(FakeAccess(store, ownership = LegacyRoomOwnership.PENDING))

        val slot = extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "lobby")).first()

        assertEquals(ChatExtensionInputSlot.ReadOnly, slot)
    }

    private class FakeAccess(
        private val store: NativeChatStore,
        private val ownership: LegacyRoomOwnership,
    ) : ProductChatStoreAccess {
        override fun chatDatabaseFile(): File = File("/tmp/chat.sqlite3")
        override suspend fun awaitStore(): NativeChatStore = store
        override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership = ownership
    }
}
