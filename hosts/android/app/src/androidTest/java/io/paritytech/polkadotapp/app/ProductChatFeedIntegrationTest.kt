package io.paritytech.polkadotapp.app

import android.content.Context
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.WebResourceResponse
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.testing.HiltAndroidTest
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoSet
import io.parity.truapi.ChatHostBridge
import io.parity.truapi.HostBridge
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.parity.truapi.LocalhostBridgeBootstrap
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtensionProvider
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.MatchRendererCustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatMessagePlacement
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_api.model.toChatId
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRoomFooterRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatExtension
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIBootstrapInstaller
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIStack
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorkerRefCounter
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorkerReference
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.WorkerModalityApi
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.ChatFeedApply
import uniffi.truapi.ChatFeedApplyOutcome
import uniffi.truapi.ChatFeedMatches
import uniffi.truapi.ChatFeedRead
import uniffi.truapi.ChatFeedRoomSnapshot
import uniffi.truapi.ChatFeedWrite
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatStoredMessage
import uniffi.truapi.ExecutableKind
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostRejection
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import uniffi.truapi.RemotePermission
import java.lang.reflect.Proxy
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import javax.inject.Inject
import kotlin.io.path.createTempDirectory

/**
 * A product's `chat.updateFeed` through the whole Android host: the product SDK in a web view, the core's wire
 * bridge and dispatch, the core's feed rules, and the product chat bridge on the app's chat engine and Room store.
 * Nothing here names a write: the core decides each one, and the recorder lists every `readFeed` and `applyFeed`
 * the core made.
 */
@HiltAndroidTest
@RunWith(AndroidJUnit4::class)
class ProductChatFeedIntegrationTest : BaseIntegrationTest() {
    @Inject lateinit var chatEngine: ChatEngine
    @Inject lateinit var chatMessages: ChatMessageRepository
    @Inject lateinit var roomFooters: ProductRoomFooterRepository
    @Inject lateinit var imageResolver: ProductImageResolver
    @Inject lateinit var resolveProduct: ResolveProductUseCase

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val product = Product(ProductId.parse("game.testnet").getOrThrow(), "Game", icon = null)
    private val engineScope = object : ComputationalScope, CoroutineScope by CoroutineScope(SupervisorJob() + Dispatchers.Default) {}
    private val reports = Reports()
    private lateinit var recorder: RecordingChatBridge
    private lateinit var runtime: TrUAPIHostRuntime
    private lateinit var execution: TrUAPIProductExecution
    private lateinit var webView: WebView
    private lateinit var roomId: String

    @Before
    fun openProduct() = runBlocking {
        recorder = RecordingChatBridge(ProductChatHostBridge(product.id, boundChatMessaging()))
        val bridge = InertBridge()
        runtime = TrUAPIHostRuntime(
            bridge,
            HostRuntimeConfig(
                hostName = "Chat feed test",
                stack = TrUAPIStack.bundled(context),
                databaseDirectory = createTempDirectory("truapi").toString(),
            ),
        )
        // Chat answers only a signed-in user.
        runtime.activateLocalSession(ByteArray(32) { 7 })
        execution = runtime.openProductExecution(bridge, ProductExecutionConfig(product.id, ExecutableKind.WORKER), chat = recorder)
        loadProductPage()
        roomId = call(
            """
            const created = await truapiTestSdk.getClientSync().chat.createRoom({
                roomIdSource: "${UUID.randomUUID()}", name: "Lobby",
                config: { productSource: false, reactionDetails: false },
            });
            if (created.isErr()) throw new Error("createRoom failed: " + created.error.tag);
            return created.value.roomId;
            """,
        )
    }

    @After
    fun closeProduct() {
        if (::webView.isInitialized) instrumentation.runOnMainSync { webView.destroy() }
        if (::execution.isInitialized) execution.close()
        if (::runtime.isInitialized) runtime.close()
        engineScope.cancel()
        FeedExtensions.extensions.value = emptyList()
    }

    @Test
    fun aNewMessageIsReadThenWrittenAtTheIdTheCoreChose() = runBlocking {
        assertEquals("Applied", post("m1", "hi"))

        val messages = messages()
        assertEquals(listOf("hi"), messages.map { (it.content as ChatMessage.Content.Text).text })
        assertEquals(
            listOf(
                Call.Read(ChatFeedRead("m1", null)),
                Call.Apply(ChatFeedWrite.Insert(messages.single().id, null), ChatFeedApplyOutcome.Committed),
            ),
            recorder.calls,
        )
    }

    /** The control: a host that does not serve the store gets no call, and the product an `Unsupported`. */
    @Test
    fun aHostThatDoesNotServeTheStoreAnswersUnsupported() = runBlocking {
        recorder.servesFeedOverride = false
        reopenExecution()

        assertEquals("Unsupported", post("m1", "hi"))

        assertEquals(emptyList<Call>(), recorder.calls)
        assertEquals(emptyList<ChatMessage>(), messages())
    }

    @Test
    fun aSecondNewMessageWithTheSameIdIsADuplicate() = runBlocking {
        post("m1", "first")
        recorder.reset()

        assertEquals("DuplicateMessage", post("m1", "second"))

        assertEquals(listOf(Call.Read(ChatFeedRead("m1", null))), recorder.calls)
        assertEquals(listOf("first"), messages().map { (it.content as ChatMessage.Content.Text).text })
    }

    /**
     * Both updates read the empty room before either writes: the recorder holds each read until both have answered.
     * Both ask to insert. The store commits one, and finds the room changed for the other, which then reads the first
     * message and is refused without a second insert.
     */
    @Test
    fun twoConcurrentNewMessagesWithOneIdStoreOne() = runBlocking {
        recorder.readGate = Rendezvous(parties = 2)

        val answers = call(
            answerFunction + """
            const message = (text) => ({ tag: "New", value: {
                messageId: "m1", origin: { participantId: "product" }, timestamp: 1700000000000n,
                body: { tag: "Text", value: { text } }, status: "Sent", reactions: [], request: false,
            } });
            const chat = truapiTestSdk.getClientSync().chat;
            const answers = await Promise.all(["a", "b"].map((text) => chat.updateFeed({ roomId: "$roomId", update: message(text) }).then(answer)));
            return answers.sort().join(",");
            """,
        )

        assertEquals("Applied,DuplicateMessage", answers)
        val calls = recorder.calls
        val read = Call.Read(ChatFeedRead("m1", null))
        assertEquals(listOf(read, read), calls.take(2))
        val applies = calls.drop(2).map { it as Call.Apply }
        val messages = messages()
        assertEquals(1, messages.size)
        val insert = ChatFeedWrite.Insert(messages.single().id, null)
        assertEquals(listOf(insert, insert), applies.map { it.write })
        assertEquals(1, applies.count { it.outcome == ChatFeedApplyOutcome.Committed })
        val landed = ChatFeedMatches(pushed = ChatStoredMessage(messages.single().id, ChatMessageAuthor.PRODUCT), bare = null)
        assertEquals(
            listOf(landed),
            applies.mapNotNull { (it.outcome as? ChatFeedApplyOutcome.Changed)?.current?.target },
        )
        assertEquals(1, unread())
    }

    /** The core decides from what the store reads, so an edit of a message of the user is refused before any write. */
    @Test
    fun anEditOfAMessageOfTheUserIsRefusedWithoutAWrite() = runBlocking {
        val mine = saveUserMessage("mine")

        val answer = updateFeed(
            """{ tag: "Edited", value: { messageId: "${mine.id}", body: { tag: "Text", value: { text: "theirs" } }, editedAt: 1700000000500n } }""",
        )

        assertEquals("NotOwner", answer)
        assertEquals(listOf(Call.Read(ChatFeedRead(mine.id, null))), recorder.calls)
        assertEquals(listOf("mine"), messages().map { (it.content as ChatMessage.Content.Text).text })
    }

    /**
     * The quoted message lands between the read and the write: the first write finds the room changed, and the core
     * writes again with the quote it can now resolve.
     */
    @Test
    fun aQuoteThatLandsAfterTheReadIsWrittenOnTheSecondWrite() = runBlocking {
        val quoted = ChatMessage.new(chatId = chatId(), content = ChatMessage.Content.Text("question"), origin = ChatMessageOrigin.User)
        recorder.afterNextRead = { save(quoted) }

        assertEquals("Applied", post("m2", "answer", replyTo = quoted.id))

        val calls = recorder.calls
        assertEquals(Call.Read(ChatFeedRead("m2", quoted.id)), calls.first())
        val writes = calls.drop(1).map { (it as Call.Apply).write as ChatFeedWrite.Insert }
        assertEquals(listOf(null, quoted.id), writes.map { it.replyTo })
        assertTrue(calls[1].let { it is Call.Apply && it.outcome is ChatFeedApplyOutcome.Changed })
        assertEquals(ChatFeedApplyOutcome.Committed, (calls.last() as Call.Apply).outcome)
        assertEquals(setOf(quoted.id, writes.last().storedId), messages().map { it.id }.toSet())
    }

    /** The store may have committed a write whose answer the core did not get, so the core never writes it again. */
    @Test
    fun aWriteWhoseAnswerIsLostIsNotWrittenAgain() = runBlocking {
        recorder.loseNextAnswer = true

        assertEquals("HostFailure", post("m1", "once"))

        val messages = messages()
        assertEquals(listOf("once"), messages.map { (it.content as ChatMessage.Content.Text).text })
        assertEquals(
            listOf(
                Call.Read(ChatFeedRead("m1", null)),
                Call.Apply(ChatFeedWrite.Insert(messages.single().id, null), ChatFeedApplyOutcome.Committed),
            ),
            recorder.calls,
        )
    }

    // The product chat bridge as the worker supervisor binds it, on a chat engine running this product's extension.
    private suspend fun boundChatMessaging(): ProductChatMessaging {
        val bound = CompletableDeferred<ProductChatMessaging>()
        val refCounter = object : ProductWorkerRefCounter {
            override suspend fun acquire(productId: ProductId, label: String): ProductWorkerReference = object : ProductWorkerReference {
                override suspend fun worker(): ProductWorker = throw IllegalStateException("this test runs no worker")

                override suspend fun enableModalityApi(api: WorkerModalityApi) {
                    if (api is WorkerModalityApi.Chat) bound.complete(api.messaging)
                }

                override fun release() = Unit
            }

            override fun chatMessaging(productId: ProductId): ProductChatMessaging = error("unused")
        }
        FeedExtensions.extensions.value =
            listOf(ProductChatExtension(context, product, refCounter, imageResolver, resolveProduct, roomFooters))
        with(engineScope) { chatEngine.startExtensions() }
        return withTimeout(15_000) { bound.await() }
    }

    private fun reopenExecution() {
        instrumentation.runOnMainSync { webView.destroy() }
        execution.close()
        val bridge = InertBridge()
        execution = runtime.openProductExecution(bridge, ProductExecutionConfig(product.id, ExecutableKind.WORKER), chat = recorder)
        loadProductPage()
    }

    private fun loadProductPage() {
        val endpoint = execution.startWsBridge()
        val testSdk = instrumentation.context.assets.open("truapi-test-sdk.js").bufferedReader().use { it.readText() }
        val loaded = CountDownLatch(1)
        reports.onReady = { loaded.countDown() }
        instrumentation.runOnMainSync {
            webView = WebView(context)
            webView.settings.javaScriptEnabled = true
            webView.addJavascriptInterface(reports, "feedReport")
            webView.webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                    WebResourceResponse("text/html", "UTF-8", PAGE.byteInputStream())
            }
            TrUAPIBootstrapInstaller(context).installerFor(setOf("http://localhost"), "chat-feed-test")(
                LocalhostBridgeBootstrap.script(endpoint.port, endpoint.token) + "\n" + testSdk,
            )(webView)
            webView.loadUrl("http://localhost/")
        }
        assertTrue("the product page did not load", loaded.await(15, TimeUnit.SECONDS))
    }

    /** Runs [body] as an async function in the product page and answers what it returns. */
    private fun call(body: String): String {
        instrumentation.runOnMainSync {
            webView.evaluateJavascript(
                "(async () => { $body })().then(value => feedReport.result(String(value)))" +
                    ".catch(error => feedReport.result('error: ' + (error && error.message)));",
                null,
            )
        }
        val result = reports.results.poll(30, TimeUnit.SECONDS) ?: error("the product page did not answer")
        check(!result.startsWith("error: ")) { result }
        return result
    }

    private fun updateFeed(update: String): String = call(
        answerFunction + """
        return answer(await truapiTestSdk.getClientSync().chat.updateFeed({ roomId: "$roomId", update: $update }));
        """,
    )

    private fun post(messageId: String, text: String, replyTo: String? = null): String {
        val reply = replyTo?.let { """reply: { messageId: "$it" },""" } ?: ""
        return updateFeed(
            """{ tag: "New", value: {
                messageId: "$messageId", origin: { participantId: "product" }, timestamp: 1700000000000n,
                body: { tag: "Text", value: { text: "$text" } }, status: "Sent", $reply reactions: [], request: false,
            } }""",
        )
    }

    private fun chatId(): ChatId = ProductChatIdParameter(roomId).toChatId(product.id.toChatExtensionId())

    private suspend fun messages(): List<ChatMessage> = chatMessages.getMessages(chatId(), decoder)

    // The messages of the product that the room counts as unread.
    private suspend fun unread(): Int =
        messages().count { it.origin is ChatMessageOrigin.Extension && it.status == ChatMessage.Status.NEW }

    private suspend fun saveUserMessage(text: String): ChatMessage =
        ChatMessage.new(chatId = chatId(), content = ChatMessage.Content.Text(text), origin = ChatMessageOrigin.User)
            .also { save(it) }

    // As the chat screen saves a message of the user.
    private suspend fun save(message: ChatMessage) {
        chatMessages.saveMessage(message, decoder, placement = ChatMessagePlacement.Latest)
    }

    private sealed interface Call {
        data class Read(val read: ChatFeedRead) : Call

        data class Apply(val write: ChatFeedWrite, val outcome: ChatFeedApplyOutcome) : Call
    }

    /**
     * The product chat bridge as the core reaches it, with every feed call the core made listed in order. It decides
     * nothing and changes no answer; a test can run a write of its own once, after the next read has answered.
     */
    private class RecordingChatBridge(private val real: ChatHostBridge) : ChatHostBridge by real {
        private val recorded = mutableListOf<Call>()

        @Volatile var servesFeedOverride: Boolean? = null
        @Volatile var afterNextRead: (suspend () -> Unit)? = null
        @Volatile var loseNextAnswer = false

        /** Holds each read, after its read transaction ended and before the core gets its snapshot, until all have read. */
        @Volatile var readGate: Rendezvous? = null

        val calls: List<Call> get() = synchronized(recorded) { recorded.toList() }

        fun reset() = synchronized(recorded) { recorded.clear() }

        override val servesFeed: Boolean get() = servesFeedOverride ?: real.servesFeed

        override suspend fun readFeed(roomId: String, read: ChatFeedRead): ChatFeedRoomSnapshot? {
            val snapshot = real.readFeed(roomId, read)
            synchronized(recorded) { recorded += Call.Read(read) }
            afterNextRead?.also { afterNextRead = null }?.invoke()
            readGate?.let { if (!it.arrive()) throw HostRejection.Rejected("the other reads did not reach the store") }
            return snapshot
        }

        override suspend fun applyFeed(roomId: String, apply: ChatFeedApply): ChatFeedApplyOutcome {
            val outcome = real.applyFeed(roomId, apply)
            synchronized(recorded) { recorded += Call.Apply(apply.write, outcome) }
            if (loseNextAnswer) {
                loseNextAnswer = false
                throw HostRejection.Rejected("the answer of the write was lost")
            }
            return outcome
        }
    }

    /**
     * A meeting point for a fixed number of parties. Each suspends, without blocking a thread, until the last one
     * arrives; a party that arrives after them passes. [arrive] answers false for a party still waiting after ten
     * seconds. The bound only ends a test that would otherwise hang; it orders nothing.
     */
    private class Rendezvous(private val parties: Int) {
        private val arrived = AtomicInteger()
        private val all = CompletableDeferred<Unit>()

        suspend fun arrive(): Boolean {
            if (arrived.incrementAndGet() >= parties) all.complete(Unit)
            return withTimeoutOrNull(10_000) { all.await() } != null
        }
    }

    private class InertBridge : HostBridge {
        override val storage: HostStorage = unused()
        override val coreStorage = object : HostCoreStorage {
            private val values = ConcurrentHashMap<List<Byte>, ByteArray>()
            override suspend fun read(key: ByteArray): ByteArray? = values[key.toList()]
            override suspend fun write(key: ByteArray, value: ByteArray) { values[key.toList()] = value }
            override suspend fun clear(key: ByteArray) { values.remove(key.toList()) }
        }
        override suspend fun navigateTo(url: String) = Unit
        override suspend fun featureSupported(request: HostFeatureSupportedRequest) = false
        override suspend fun remotePermission(product: ProductExecutionConfig, request: RemotePermission) = PermissionDecision.DENY
        override suspend fun devicePermission(product: ProductExecutionConfig, request: HostDevicePermissionRequest) =
            PermissionDecision.DENY
    }

    private class Reports {
        @Volatile var onReady: () -> Unit = {}
        val results = LinkedBlockingQueue<String>()
        @JavascriptInterface fun ready() = onReady()
        @JavascriptInterface fun result(value: String) { results.add(value) }
    }

    /** Puts this test's product extension beside the app's, for the chat engine to run. */
    object FeedExtensions : ExternalExtensionProvider {
        val extensions = MutableStateFlow<List<ExternalExtension>>(emptyList())

        override fun observeExtensions(): StateFlow<List<ExternalExtension>> = extensions
    }

    @Module
    @InstallIn(SingletonComponent::class)
    object FeedExtensionsModule {
        @Provides
        @IntoSet
        fun feedExtensions(): ExternalExtensionProvider = FeedExtensions
    }

    companion object {
        private val decoder = MatchRendererCustomContentDecoder(emptyMap())

        /** `Applied`, the domain error, or the tag of any other error. */
        private val answerFunction = """
            const answer = (result) => {
                if (result.isOk()) return "Applied";
                const error = result.error;
                return error.tag === "Domain" ? String(error.value.value) : error.tag;
            };
        """.trimIndent() + "\n"

        private const val PAGE = "<!doctype html><html><script>feedReport.ready();</script></html>"

        @Suppress("UNCHECKED_CAST")
        private inline fun <reified T> unused(): T = Proxy.newProxyInstance(
            T::class.java.classLoader, arrayOf(T::class.java),
        ) { _, method, _ -> error("Unexpected ${T::class.java.simpleName}.${method.name}") } as T
    }
}
