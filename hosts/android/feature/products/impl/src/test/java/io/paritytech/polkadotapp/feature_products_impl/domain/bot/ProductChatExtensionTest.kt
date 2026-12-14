package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import android.content.Context
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.HOST_DEFAULT_CHAT_ROOM_CONFIG
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionInputSlot
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomResult
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.CreateRoomStatus
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.CustomPreviewData
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedUpdateModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageIds
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageStatusModel
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRoomFooterRepository
import io.paritytech.polkadotapp.feature_products_impl.data.repository.RealProductRoomFooterRepository
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.CreateProductRoomRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatIcon
import io.paritytech.polkadotapp.feature_products_impl.domain.product.productIconUri
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorkerRefCounter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorkerReference
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RecordingWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.WorkerModalityApi
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.footer.ProductRoomFooterCardRenderer
import io.paritytech.polkadotapp.feature_products_impl.presentation.bot.menu.ProductChatMenuRenderer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatCustomMessage
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomDeleteDecision
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ProductId
import uniffi.truapi.chatFeedLookup

private const val ROOM = "truapi-playground"
private const val FRESH_ROOM = "fresh"

class ProductChatExtensionTest {
    private val product = Product(ProductId.parse("truapi-playground.dot").getOrThrow(), "TrUAPI Playground", icon = null)
    private val extensionId = product.id.toChatExtensionId()
    private val footerStorage = InMemoryRoomFooterStorage()
    private val roomFooters = RealProductRoomFooterRepository(footerStorage)

    private val room = ChatId.forExtensionRoom(extensionId, ROOM)

    private fun extension(
        refCounter: ProductWorkerRefCounter,
        footers: ProductRoomFooterRepository = roomFooters,
    ) = ProductChatExtension(
        mockk<Context>(relaxed = true),
        product,
        refCounter,
        mockk(),
        mockk(),
        footers,
    )

    private fun placedByHost(refCounter: ProductWorkerRefCounter) = ProductChatExtension(
        mockk<Context>(relaxed = true),
        product,
        refCounter,
        mockk(),
        mockk(),
        roomFooters,
        ProductChatExtensionOrigin.PlacedByHost,
    )

    private class FakeRefCounter(
        private val booted: ProductWorker? = null,
        private val bootFailure: Throwable? = null,
    ) : ProductWorkerRefCounter {
        var chatSurface: ProductChatMessaging? = null

        override suspend fun acquire(productId: ProductId, label: String): ProductWorkerReference {
            return object : ProductWorkerReference {
                override suspend fun worker(): ProductWorker = booted ?: throw requireNotNull(bootFailure)
                override suspend fun enableModalityApi(api: WorkerModalityApi) {
                    chatSurface = (api as WorkerModalityApi.Chat).messaging
                }

                override fun release() = Unit
            }
        }

        override fun chatMessaging(productId: ProductId): ProductChatMessaging = FakeChatMessaging()
    }

    private fun chatExtensionContext(
        scope: CoroutineScope,
        ownRooms: Flow<List<ChatId>>,
        incoming: Flow<ChatMessage> = emptyFlow(),
    ): ChatExtensionContext {
        val computationalScope = object : ComputationalScope, CoroutineScope by scope {}

        return mockk<ChatExtensionContext>(relaxed = true).also {
            every { it.scope } returns computationalScope
            every { it.subscribeNewMessages(any(), any()) } returns incoming
            every { it.subscribeOwnRooms() } returns ownRooms
        }
    }

    private fun TestScope.withChatHost(
        ownRooms: Flow<List<ChatId>> = emptyFlow(),
        incoming: Flow<ChatMessage> = emptyFlow(),
        block: context(ChatExtensionContext) (CoroutineScope) -> Unit,
    ) {
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))
        try {
            with(chatExtensionContext(hostScope, ownRooms, incoming)) { block(hostScope) }
            advanceUntilIdle()
        } finally {
            hostScope.cancel()
        }
    }

    @Test
    fun `a user message in a named room reaches the worker with that room`() = runTest {
        val worker = RecordingWorker()
        val message = ChatMessage.new(
            chatId = ChatId.forExtensionRoom(extensionId, ROOM),
            content = ChatMessage.Content.Text("hello"),
            origin = ChatMessageOrigin.User,
        )

        withChatHost(incoming = flowOf(message)) {
            extension(FakeRefCounter(worker)).startGlobalWork()
        }

        assertEquals(listOf<Pair<ProductChatIdParameter?, String>>(ProductChatIdParameter(ROOM) to "hello"), worker.delivered)
    }

    @Test
    fun `a boot failure does not take the chat host down with it`() = runTest {
        val refCounter = FakeRefCounter(bootFailure = IllegalStateException("core runtime unavailable"))
        val extension = extension(refCounter)
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))

        try {
            with(chatExtensionContext(hostScope, emptyFlow(), emptyFlow())) { extension.startGlobalWork() }
            advanceUntilIdle()

            assertTrue("the throw must not cancel the chat host", hostScope.isActive)
        } finally {
            hostScope.cancel()
        }
    }

    @Test
    fun `disposing stops the inbound collector instead of leaking it`() = runTest {
        val worker = RecordingWorker()
        val incoming = MutableSharedFlow<ChatMessage>(extraBufferCapacity = 4)
        val extension = extension(FakeRefCounter(worker))
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))

        try {
            with(chatExtensionContext(hostScope, emptyFlow(), incoming)) { extension.startGlobalWork() }
            advanceUntilIdle()
            incoming.tryEmit(textMessage("before"))
            advanceUntilIdle()
            assertEquals(1, incoming.subscriptionCount.value)

            extension.dispose()
            advanceUntilIdle()

            assertEquals("the collector must not outlive the extension", 0, incoming.subscriptionCount.value)
            assertEquals(listOf("before"), worker.delivered.map { it.second })
        } finally {
            hostScope.cancel()
        }
    }

    @Test
    fun `a feed update reaches the chat store with the lookup of the core's rules for its room`() = runTest {
        val refCounter = FakeRefCounter(RecordingWorker())
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val context = chatExtensionContext(hostScope, emptyFlow())
        val update = ChatFeedUpdate.StatusChanged("m1", ChatMessageStatus.READ)
        val lookup = chatFeedLookup(ProductMessageIds.chatKey(room), update)
        val model = ProductFeedUpdateModel.StatusChanged("m1", ProductMessageStatusModel.READ)
        coEvery { context.applyFeedUpdate(room, lookup, false, model) } returns Result.success(ChatFeedOutcome.Applied)
        try {
            with(context) { extension(refCounter).startGlobalWork() }
            advanceUntilIdle()
        } finally {
            hostScope.cancel()
        }

        val outcome = requireNotNull(refCounter.chatSurface).applyFeedUpdate(ProductChatIdParameter(ROOM), update, persist = false)

        assertEquals(ChatFeedOutcome.Applied, outcome.getOrNull())
    }

    private fun textMessage(text: String) = ChatMessage.new(
        chatId = ChatId.forExtensionRoom(extensionId, ROOM),
        content = ChatMessage.Content.Text(text),
        origin = ChatMessageOrigin.User,
    )

    @Test
    fun `an empty footer hides the input of that room alone`() = runTest {
        val refCounter = FakeRefCounter(RecordingWorker())
        val extension = extension(refCounter)

        withChatHost { extension.startGlobalWork() }
        val messaging = requireNotNull(refCounter.chatSurface)

        assertEquals(ChatExtensionInputSlot.TextInput, extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, ROOM)).first())

        messaging.setRoomFooter(ProductChatIdParameter(ROOM), ProductRoomFooter.Empty)

        assertEquals(ChatExtensionInputSlot.Hidden, extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, ROOM)).first())
        assertEquals(ChatExtensionInputSlot.TextInput, extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "other")).first())
    }

    @Test
    fun `a docked card takes the place of the input until the text input is asked back`() = runTest {
        val refCounter = FakeRefCounter(RecordingWorker())
        val extension = ProductChatExtension(mockk<Context>(relaxed = true), product, refCounter, mockk(), mockk(), roomFooters)
        withChatHost { extension.startGlobalWork() }
        val messaging = requireNotNull(refCounter.chatSurface)
        val room = ChatId.forExtensionRoom(extensionId, ROOM)

        val card = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), card)
        val slotWithCard = extension.observeInputSlot(room).first()
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), ProductRoomFooter.TextInput)

        assertEquals(
            listOf(card, ChatExtensionInputSlot.TextInput),
            listOf(slotWithCard.dockedCard(), extension.observeInputSlot(room).first()),
        )
    }

    @Test
    fun `a docked card reaches the input slot of its room and leaves it on an empty footer`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val extension = ProductChatExtension(mockk<Context>(relaxed = true), product, refCounter, mockk(), mockk(), roomFooters)
        withChatHost { extension.startGlobalWork() }
        val messaging = requireNotNull(refCounter.chatSurface)
        val room = ChatId.forExtensionRoom(extensionId, ROOM)
        val card = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())

        // When
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), card)
        val slotWithCard = extension.observeInputSlot(room).first()
        val otherRoomSlot = extension.observeInputSlot(ChatId.forExtensionRoom(extensionId, "other")).first()
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), ProductRoomFooter.Empty)

        // Then
        assertEquals(
            listOf(card, ChatExtensionInputSlot.TextInput, ChatExtensionInputSlot.Hidden),
            listOf(slotWithCard.dockedCard(), otherRoomSlot, extension.observeInputSlot(room).first()),
        )
    }

    @Test
    fun `a card replaced in the same room reaches the input slot as a new renderer`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val extension = ProductChatExtension(mockk<Context>(relaxed = true), product, refCounter, mockk(), mockk(), roomFooters)
        withChatHost { extension.startGlobalWork() }
        val messaging = requireNotNull(refCounter.chatSurface)
        val room = ChatId.forExtensionRoom(extensionId, ROOM)
        val first = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())
        val second = ProductRoomFooter.Card("confirm", byteArrayOf(2).toDataByteArray())

        val slots = mutableListOf<ChatExtensionInputSlot>()
        val collector = launch { extension.observeInputSlot(room).toList(slots) }
        runCurrent()

        // When
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), first)
        runCurrent()
        messaging.setRoomFooter(ProductChatIdParameter(ROOM), second)
        runCurrent()
        collector.cancel()

        // Then
        assertEquals(listOf(null, first, second), slots.map { it.dockedCard() })
    }

    @Test
    fun `a docked card outlives the extension that docked it`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val extension = ProductChatExtension(mockk<Context>(relaxed = true), product, refCounter, mockk(), mockk(), roomFooters)
        withChatHost { extension.startGlobalWork() }
        val card = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())
        requireNotNull(refCounter.chatSurface).setRoomFooter(ProductChatIdParameter(ROOM), card)

        // When
        val restarted = ProductChatExtension(mockk<Context>(relaxed = true), product, FakeRefCounter(RecordingWorker()), mockk(), mockk(), RealProductRoomFooterRepository(footerStorage))

        // Then
        assertEquals(card, restarted.observeInputSlot(ChatId.forExtensionRoom(extensionId, ROOM)).first().dockedCard())
    }

    private fun TestScope.hostedRooms(
        refCounter: FakeRefCounter,
        extension: ProductChatExtension,
    ): Pair<ChatExtensionContext, ProductChatHostBridge> {
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val context = chatExtensionContext(hostScope, emptyFlow())
        coEvery { context.createProductRoom(any(), any()) } answers {
            Result.success(CreateRoomResult(firstArg<CreateRoomRequest>().chatId, CreateRoomStatus.New))
        }
        coEvery { context.deleteProductRoom(any()) } returns Result.success(ChatRoomDeleteDecision.DELETE)
        try {
            with(context) { extension.startGlobalWork() }
            advanceUntilIdle()
        } finally {
            hostScope.cancel()
        }
        return context to ProductChatHostBridge(product.id, requireNotNull(refCounter.chatSurface))
    }

    // A room that the product deletes and creates again under the same id is a new room. It starts with the footer of
    // a room that never existed, not with the card docked in the room before it, also after a restart.
    @Test
    fun `a room created again after its deletion starts with the footer of a fresh room`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val productExtension = extension(refCounter)
        val (context, bridge) = hostedRooms(refCounter, productExtension)
        bridge.createRoom(ROOM, "Playground", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)
        bridge.createRoom(FRESH_ROOM, "Fresh", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)
        bridge.setRoomFooter(ROOM, ChatRoomFooter.Card(ChatCustomMessage("stale-card", byteArrayOf(7, -7))))
        val dockedBeforeDeletion = productExtension.observeInputSlot(room).first().dockedCard()

        // When
        bridge.deleteRoom(ROOM)
        bridge.createRoom(ROOM, "Playground", null, HOST_DEFAULT_CHAT_ROOM_CONFIG)

        // Then
        coVerify { context.deleteProductRoom(room) }
        val freshRoomSlot = productExtension.observeInputSlot(ChatId.forExtensionRoom(extensionId, FRESH_ROOM)).first()
        val restarted = extension(FakeRefCounter(RecordingWorker()), RealProductRoomFooterRepository(footerStorage))
        assertEquals(
            listOf(ProductRoomFooter.Card("stale-card", byteArrayOf(7, -7).toDataByteArray()), freshRoomSlot, freshRoomSlot),
            listOf(dockedBeforeDeletion, productExtension.observeInputSlot(room).first(), restarted.observeInputSlot(room).first()),
        )
    }

    @Test
    fun `deleting a room keeps the footers of the product's other rooms`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val productExtension = extension(refCounter)
        val (_, bridge) = hostedRooms(refCounter, productExtension)
        val otherRoom = ChatId.forExtensionRoom(extensionId, FRESH_ROOM)
        bridge.setRoomFooter(ROOM, ChatRoomFooter.Card(ChatCustomMessage("register", byteArrayOf(1))))
        bridge.setRoomFooter(FRESH_ROOM, ChatRoomFooter.Card(ChatCustomMessage("confirm", byteArrayOf(2))))

        // When
        bridge.deleteRoom(ROOM)

        // Then
        val restarted = extension(FakeRefCounter(RecordingWorker()), RealProductRoomFooterRepository(footerStorage))
        val kept = ProductRoomFooter.Card("confirm", byteArrayOf(2).toDataByteArray())
        assertEquals(
            listOf(kept, kept),
            listOf(productExtension.observeInputSlot(otherRoom).first().dockedCard(), restarted.observeInputSlot(otherRoom).first().dockedCard()),
        )
    }

    // The room is still there, so it keeps what it shows.
    @Test
    fun `a deletion that fails keeps the footer of the room`() = runTest {
        // Given
        val refCounter = FakeRefCounter(RecordingWorker())
        val productExtension = extension(refCounter)
        val (context, bridge) = hostedRooms(refCounter, productExtension)
        coEvery { context.deleteProductRoom(room) } returns Result.failure(IllegalStateException("database unavailable"))
        bridge.setRoomFooter(ROOM, ChatRoomFooter.Card(ChatCustomMessage("register", byteArrayOf(1))))

        // When
        val deletion = runCatching { bridge.deleteRoom(ROOM) }

        // Then
        val restarted = extension(FakeRefCounter(RecordingWorker()), RealProductRoomFooterRepository(footerStorage))
        val card = ProductRoomFooter.Card("register", byteArrayOf(1).toDataByteArray())
        assertEquals(
            listOf(true, card, card),
            listOf(deletion.isFailure, productExtension.observeInputSlot(room).first().dockedCard(), restarted.observeInputSlot(room).first().dockedCard()),
        )
    }

    @Test
    fun `the roomless default chat is not a product room`() = runTest {
        val refCounter = FakeRefCounter(RecordingWorker())
        val ownRooms = flowOf(listOf(ChatId.forExtension(extensionId), ChatId.forExtensionRoom(extensionId, ROOM)))

        withChatHost(ownRooms) {
            extension(refCounter).startGlobalWork()
        }

        val rooms = requireNotNull(refCounter.chatSurface).subscribeChatRooms().first()
        assertEquals(listOf(ROOM to RoomParticipation.ROOM_HOST), rooms.map { it.roomId to it.participatingAs })
    }

    private suspend fun ProductChatExtension.pinnedAndRemovable(chatId: ChatId): Pair<ChatPreview?, Boolean> = coroutineScope {
        val computationalScope = object : ComputationalScope, CoroutineScope by this {}
        val preview = with(computationalScope) { customChatPreviewDelegate(chatId).provider.provide().first() }
        preview to (customMenuRenderer(chatId) as ProductChatMenuRenderer).removable
    }

    // The host put it there, so it holds the top of the list rather than competing on recency,
    // and nobody can remove it: a removal would only hide the row until the next launch while
    // its worker kept running.
    @Test
    fun `a host-placed chat is pinned above the rest and offers no removal`() = runTest {
        val extension = placedByHost(FakeRefCounter(RecordingWorker()))

        assertEquals(
            ChatPreview.Custom(Order.PinToTop, CustomPreviewData.FromMessage, ChatPreview.Custom.BadgeStyle.UNREAD) to false,
            extension.pinnedAndRemovable(ChatId.forExtensionRoom(extensionId, "jollity")),
        )
    }

    @Test
    fun `an ordinary product's chat competes on recency and can be removed`() = runTest {
        val extension = extension(FakeRefCounter(RecordingWorker()))

        assertEquals(null to true, extension.pinnedAndRemovable(ChatId.forExtensionRoom(extensionId, ROOM)))
    }

    // The room and its configuration go to the chat store in one call, which commits them together.
    @Test
    fun `registering a room sends the room and its configuration together`() = runTest {
        val refCounter = FakeRefCounter(RecordingWorker())
        val hostScope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val context = chatExtensionContext(hostScope, emptyFlow())
        val chatId = ChatId.forExtensionRoom(extensionId, ROOM)
        val icon = "data:image/png;base64,iVBORw0KGgo="
        val config = HOST_DEFAULT_CHAT_ROOM_CONFIG.copy(reactionDetails = true)
        coEvery { context.createProductRoom(any(), config) } returns Result.success(CreateRoomResult(chatId, CreateRoomStatus.Exists))

        val result = try {
            with(context) { extension(refCounter).startGlobalWork() }
            advanceUntilIdle()
            val roomIcon = ProductChatIcon.fromString(icon).getOrThrow()
            requireNotNull(refCounter.chatSurface).createRoom(CreateProductRoomRequest(ProductChatIdParameter(ROOM), "Polkadot", roomIcon), config)
        } finally {
            hostScope.cancel()
        }

        assertEquals(CreateRoomStatus.Exists, result.getOrNull()?.status)
        coVerify {
            context.createProductRoom(
                withArg { assertEquals(Triple(chatId, "Polkadot", icon), Triple(it.chatId, it.name, it.icon)) },
                config,
            )
        }
    }

    // Until the worker registers an icon for its room, the chat shows the one the manifest declares.
    @Test
    fun `a product's chat defaults to its manifest icon`() {
        val extension = extension(FakeRefCounter(RecordingWorker()))

        assertEquals(product.id.productIconUri(), extension.defaultRoomMetadata.icon)
    }
}

private fun ChatExtensionInputSlot.dockedCard(): ProductRoomFooter.Card? =
    ((this as? ChatExtensionInputSlot.Card)?.renderer as? ProductRoomFooterCardRenderer)?.card

private class InMemoryRoomFooterStorage : ProductRoomFooterStorage {
    private val footers = mutableMapOf<ProductId, Map<ProductChatIdParameter, ProductRoomFooter>>()

    override fun read(productId: ProductId) = footers[productId].orEmpty()

    override fun write(productId: ProductId, footers: Map<ProductChatIdParameter, ProductRoomFooter>) {
        this.footers[productId] = footers
    }
}
