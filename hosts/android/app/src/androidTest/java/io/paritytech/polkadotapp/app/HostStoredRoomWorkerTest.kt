package io.paritytech.polkadotapp.app

import android.content.ContextWrapper
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.room.Room
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.HostBridge
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.parity.truapi.LocalhostBridgeBootstrap
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.TrUAPIProductExecution
import io.parity.truapi.openExecution
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.utils.RealCoroutineDispatchers
import io.paritytech.polkadotapp.database.AppDatabase
import io.paritytech.polkadotapp.database.dao.ChatMessageDao
import io.paritytech.polkadotapp.database.model.ChatRoomLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductChatSource
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReaction
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.AlwaysFailCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.RealChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.RealChatRoomRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.LegacyProductRoomImporter
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RealProductChatStoreAccess
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.RustProductChatReader
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.middleware.ChatExtensionRegistry
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSummaryBadge
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.toLocal
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.BindableProductsBotApi
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatExtension
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIBootstrapInstaller
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIStack
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductChatWorkerFactory
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.NativeChatStore
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.ProductId
import uniffi.truapi.RemotePermission
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerLaunch
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlin.io.path.createTempDirectory
import kotlin.properties.Delegates

@RunWith(AndroidJUnit4::class)
class HostStoredRoomWorkerTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val product = ProductId.parse("rooms.testnet").getOrThrow()
    private val extensionId = productChatExtensionId(product)
    private val dispatchers = RealCoroutineDispatchers()
    private val bridge = TestBridge()

    @Test
    fun playgroundRoundTrip() = runBlocking<Unit> {
        val script = instrumentation.context.assets.open("index.js").bufferedReader().use { it.readText() }
        val directory = createTempDirectory(context.cacheDir.toPath(), "chat").toFile()
        val database = Room.inMemoryDatabaseBuilder(context, AppDatabase::class.java).build()
        try {
            seedLegacyRoom(database)
            runWorker(database, directory, script) { checkSetup() }
            runWorker(database, directory, script) { checkReopen() }
        } finally {
            database.close()
            directory.deleteRecursively()
        }
    }

    private suspend fun seedLegacyRoom(database: AppDatabase) {
        val id = chatId("legacy")
        database.chatRoomDao().insert(ChatRoomLocal(id.toLocal(), 1L, "Legacy", null))
        val removed = ChatMessageReactionContent("❤️")
        val kept = ChatMessageReactionContent("👍")
        val events = listOf(
            ChatMessage.new("original", id, ChatMessage.Content.Text("Before upgrade"), ChatMessageOrigin.Extension(extensionId)),
            ChatMessage.new("add", id, ChatMessage.Content.Reacted("original", removed), ChatMessageOrigin.User),
            ChatMessage.new("remove", id, ChatMessage.Content.ReactionRemoved("original", removed), ChatMessageOrigin.User),
            ChatMessage.new("keep", id, ChatMessage.Content.Reacted("original", kept), ChatMessageOrigin.User),
        )
        val decoder = AlwaysFailCustomContentDecoder()
        database.chatMessageDao().saveMessages(events.map { it.toLocal(decoder) }, ChatMessageDao.Placement.Latest)
        val reaction = ChatMessageReaction("original", kept, ChatMessageOrigin.User, System.currentTimeMillis())
        database.messageReactionsDao().insertReaction(reaction.toLocal(id))
    }

    private fun chatId(room: String) = ChatId.forExtensionRoom(extensionId, room)

    private suspend fun runWorker(database: AppDatabase, directory: File, script: String, check: suspend Session.() -> Unit) {
        val isolated = object : ContextWrapper(context) {
            override fun getNoBackupFilesDir() = directory
        }
        val source = mockk<LegacyProductChatSource> {
            every { roomFooter(product, "legacy") } returns LegacyProductRoomFooter.Stored(ChatRoomFooter.TextInput)
        }
        val importer = LegacyProductRoomImporter(
            database.chatRoomDao(), database.chatMessageDao(), database.messageReactionsDao(), database.messageRevisionDao(), source,
        )
        val access = RealProductChatStoreAccess(isolated, importer, dispatchers)
        val store = checkNotNull(access.awaitStore())
        try {
            assertEquals(LegacyRoomOwnership.IMPORTED, access.legacyRoomOwnership(product, "legacy"))
            val secret = ByteArray(32) { 7 }
            val config = HostRuntimeConfig(
                hostName = "Room test", stack = TrUAPIStack.bundled(context), localSessionSecret = secret,
                databaseDirectory = directory.absolutePath,
            )
            val workers = RecordingEngine()
            TrUAPIHostRuntime(bridge, config, workers).use { runtime ->
                assertTrue(runtime.setChatStore(store))
                runtime.activateLocalSession(secret)
                val session = Session(database, access, store, runtime, workers)
                try {
                    withTimeout(45_000) {
                        session.start(script)
                        session.check()
                    }
                } finally {
                    session.stop()
                }
            }
        } finally {
            store.closeDatabase()
        }
    }

    private inner class Session(
        database: AppDatabase,
        access: RealProductChatStoreAccess,
        val store: NativeChatStore,
        val runtime: TrUAPIHostRuntime,
        val workers: RecordingEngine,
    ) {
        val scope = ComputationalScope(CoroutineScope(Dispatchers.Default))
        val surface = BindableProductsBotApi()
        val runtimeProvider = mockk<TrUAPIHostRuntimeProvider> { coEvery { runtime() } returns Result.success(runtime) }
        val extension = ProductChatExtension(
            context, Product(product, "Test", null), ProductChatWorkerFactory(runtimeProvider, dispatchers), surface, mockk(), mockk(),
            chatStoreAccess = access,
        )
        val registry = mockk<ChatExtensionRegistry> {
            coEvery { getAllExtensions() } returns listOf(extension)
            coEvery { getExtensionForChat(any()) } returns extension
            every { getStaticExtensions() } returns emptyList()
            every { observeExternalExtensions() } returns flowOf(listOf(extension))
            every { observeAllExtensions() } returns flowOf(listOf(extension))
            every { observeActiveExtensions() } returns flowOf(listOf(extension))
        }
        val reader = RustProductChatReader(access)
        val rooms = RealChatRoomRepository(database.chatRoomDao(), reader)
        val engine = ChatEngine(
            chatMessageRepository = RealChatMessageRepository(
                database.chatMessageDao(), database.chatMessageCompactionDao(), database.messageReactionsDao(), rooms, dispatchers, reader,
            ),
            chatMessageProcessingRepository = mockk(), chatExtensionRegistry = registry, accountRepository = mockk(),
            contactsRepository = mockk(), messageRevisionRepository = mockk(), dmChatMessageOriginDisplayResolverFactory = mockk(),
            chatDisplayGenerator = mockk(), messageSaveProcessors = emptySet(), headerRenderers = emptyMap(),
            originConfigurations = emptyMap(), chatRoomRepository = rooms, deleteRoomUseCase = mockk(), rustProductChatReader = reader,
        )
        var webView: WebView? = null
        var execution: TrUAPIProductExecution? = null
        var control by Delegates.notNull<ChatId>()

        suspend fun start(script: String) {
            with(scope) { engine.startExtensions() }
            val attempt = workers.attempts.receive()
            val opened = attempt.openExecution(bridge, ProductChatHostBridge(product, surface))
            execution = opened
            surface.attach(opened)
            surface.subscribeChatRooms().first { rooms -> rooms.any { it.roomId == "legacy" } }
            val endpoint = opened.startWsBridge()
            val loaded = CompletableDeferred<String>()
            withContext(Dispatchers.Main) {
                val view = WebView(context)
                webView = view
                view.settings.javaScriptEnabled = true
                view.addJavascriptInterface(object {
                    @JavascriptInterface fun complete(result: String) { loaded.complete(result) }
                }, "workerReport")
                view.webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                        if (request.url.path == "/index.js") return WebResourceResponse("text/javascript", "UTF-8", script.byteInputStream())
                        val page = """<script>import('/index.js').then(() => workerReport.complete('ready'), error => workerReport.complete(String(error)))</script>"""
                        return WebResourceResponse("text/html", "UTF-8", page.byteInputStream())
                    }
                }
                TrUAPIBootstrapInstaller(context).installerFor(setOf("http://localhost"), null)(
                    LocalhostBridgeBootstrap.script(endpoint.port, endpoint.token),
                )(view)
                view.loadUrl("http://localhost/")
            }
            assertEquals("Playground worker failed to start", "ready", loaded.await())
            assertTrue(attempt.moduleStarted())
            control = chatId(store.listRooms(product).single { it.name == "TrUAPI Playground" }.roomId)
            val original = engine.subscribeMessagesFeed(chatId("legacy")).first().single()
            assertEquals("original", original.id)
            assertEquals("Before upgrade", original.text())
            val reaction = engine.subscribeReactionSummaries(original.chatId).first().getValue(original.id).single()
            assertEquals(ChatMessageUiModel.Reaction(1, "👍", reactedByUser = true), reaction)
            assertTrue(summary(original.chatId).fromProductStore)
        }

        suspend fun stop() = withContext(NonCancellable) {
            scope.coroutineContext.job.cancelAndJoin()
            withContext(Dispatchers.Main) { webView?.destroy() }
            execution?.close()
        }

        suspend fun send(text: String, expected: String, replyTo: String? = null): ChatMessage {
            val sent = engine.sendUserMessage(chatId = control, content = ChatMessage.Content.Text(text), replyToMessageId = replyTo)
            val response = withTimeoutOrNull(10_000) {
                val feed = engine.subscribeMessagesFeed(control).first { messages ->
                    messages.indexOfFirst { it.id == sent.id } > 0
                }
                feed[feed.indexOfFirst { it.id == sent.id } - 1]
            } ?: error("No worker reply to $text")
            assertTrue(response.origin is ChatMessageOrigin.Extension)
            assertTrue(response.text(), response.text().contains(expected))
            return response
        }

        suspend fun command(step: String) = send("!test-host-store $step", "host accepted")
        suspend fun confirm(step: String) = send("!test-host-store confirm $step", "$step confirmed")
        suspend fun testRoom() = store.listRooms(product).single { it.name == "Host Store Test" }
        suspend fun summary(id: ChatId) = with(scope) { engine.subscribeChatSummaries() }.first().single { it.chatId == id }

        suspend fun checkSetup() {
            val reply = send("!echo once", "Echo: once")
            send("!echo quoted", "Echo: quoted", reply.id)
            command("setup")
            val room = testRoom()
            val id = chatId(room.roomId)
            assertEquals(Order.PinToTop, summary(id).order)
            assertEquals("No messages yet", room.placeholder)
            assertTrue(room.footer is ChatRoomFooter.Card)
            confirm("setup")
            command("new")
            val unread = summary(id)
            assertEquals(ChatSummaryBadge.Unread(1), unread.badge)
            val message = (unread.preview as ChatPreview.Message).message
            assertEquals("Hello", message.text())
            confirm("new")
            assertTrue(engine.markVisibleProductMessage(id, message.id))
            assertEquals(ChatSummaryBadge.None, summary(id).badge)
            confirm("read")
            command("edit")
            assertEquals("Updated", engine.subscribeMessagesFeed(id).first().single().text())
        }

        suspend fun checkReopen() {
            val room = testRoom()
            val id = chatId(room.roomId)
            val persisted = summary(id)
            assertEquals(Order.PinToTop, persisted.order)
            assertEquals(ChatSummaryBadge.None, persisted.badge)
            assertEquals("Updated", (persisted.preview as ChatPreview.Message).message.text())
            val edited = engine.subscribeMessagesFeed(id).first().single()
            assertEquals("Updated", edited.text())
            send("!echo reopened", "Echo: reopened")
            confirm("restart")
            command("react")
            val reaction = engine.subscribeReactionSummaries(id).first().getValue(edited.id).single()
            assertEquals(ChatMessageUiModel.Reaction(1, "👍", reactedByUser = false), reaction)
            confirm("react")
            command("delete")
            assertTrue(engine.subscribeMessagesFeed(id).first().isEmpty())
            confirm("delete")
            command("delete-room")
            assertNull(store.room(product, room.roomId))
            confirm("delete-room")
            command("recreate")
            val fresh = testRoom()
            assertEquals(room.roomId, fresh.roomId)
            assertNull(fresh.placeholder)
            assertEquals(ChatRoomFooter.TextInput, fresh.footer)
            assertEquals(Order.ByTimestamp, summary(id).order)
            assertTrue(engine.subscribeMessagesFeed(id).first().isEmpty())
            val history = engine.subscribeMessagesFeed(control).first()
                .filter { it.content is ChatMessage.Content.Text && (it.text().startsWith("!echo") || it.text().startsWith("Echo:")) }
                .asReversed()
            assertEquals(
                listOf("!echo once", "Echo: once", "!echo quoted", "Echo: quoted", "!echo reopened", "Echo: reopened"),
                history.map { it.text() },
            )
            assertEquals(history[1].id, history[2].replyToMessageId)
        }
    }

    private fun ChatMessage.text() = (content as ChatMessage.Content.Text).text

    /** Hands each worker start to the test, which opens and loads it like the app's WebView host. */
    private class RecordingEngine : WorkerEngine {
        val attempts = Channel<WorkerAttempt>(Channel.UNLIMITED)

        override fun start(attempt: WorkerAttempt): WorkerLaunch {
            attempts.trySend(attempt)
            return object : WorkerLaunch {
                override fun stop() = Unit
            }
        }
    }

    private class TestBridge : HostBridge {
        override val storage = object : HostStorage {
            private val values = ConcurrentHashMap<String, ByteArray>()
            override suspend fun read(key: String) = values[key]
            override suspend fun write(key: String, value: ByteArray) { values[key] = value }
            override suspend fun clear(key: String) { values.remove(key) }
        }
        override val coreStorage = object : HostCoreStorage {
            private val values = ConcurrentHashMap<List<Byte>, ByteArray>()
            override suspend fun read(key: ByteArray) = values[key.toList()]
            override suspend fun write(key: ByteArray, value: ByteArray) { values[key.toList()] = value }
            override suspend fun clear(key: ByteArray) { values.remove(key.toList()) }
        }
        override suspend fun navigateTo(url: String) = Unit
        override suspend fun featureSupported(request: HostFeatureSupportedRequest) = false
        override suspend fun remotePermission(product: ProductExecutionConfig, request: RemotePermission) = PermissionDecision.DENY
        override suspend fun devicePermission(product: ProductExecutionConfig, request: HostDevicePermissionRequest) = PermissionDecision.DENY
    }
}