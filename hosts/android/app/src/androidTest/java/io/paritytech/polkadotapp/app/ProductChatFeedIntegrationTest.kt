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
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageIds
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
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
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
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ExecutableKind
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostChatUpdateFeedError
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
 * bridge and dispatch, and the product chat bridge on the app's chat engine and Room store, which decides each
 * update with the core's rules in its write transaction. The recorder lists the answer of every `updateFeed` the
 * core made and changes none.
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
    fun aNewMessageIsStoredUnderTheRoomScopedIdAndCountsAsUnread() = runBlocking {
        assertEquals("Applied", post("m1", "hi"))

        val messages = messages()
        assertEquals(listOf(stored("m1") to "hi"), messages.map { it.id to (it.content as ChatMessage.Content.Text).text })
        assertEquals(listOf<ChatFeedOutcome>(ChatFeedOutcome.Applied), recorder.outcomes)
        assertEquals(1, unread())
    }

    @Test
    fun aSecondNewMessageWithTheSameIdIsADuplicate() = runBlocking {
        post("m1", "first")

        assertEquals("DuplicateMessage", post("m1", "second"))

        assertEquals(listOf(ChatFeedOutcome.Applied, refused(HostChatUpdateFeedError.DUPLICATE_MESSAGE)), recorder.outcomes)
        assertEquals(listOf("first"), messages().map { (it.content as ChatMessage.Content.Text).text })
        assertEquals(1, unread())
    }

    /**
     * The bridge holds each update until both have reached it, so both enter the store together. The store decides
     * each in its write transaction, so one is stored and the other finds it. A screen that follows the message then
     * shows it. That the engine announces a message only after its transaction commits is tested on the applier.
     */
    @Test
    fun twoConcurrentNewMessagesWithOneIdStoreOne() = runBlocking {
        recorder.rendezvous = Rendezvous(parties = 2)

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
        assertEquals(
            setOf(ChatFeedOutcome.Applied, refused(HostChatUpdateFeedError.DUPLICATE_MESSAGE)),
            recorder.outcomes.toSet(),
        )
        assertEquals(2, recorder.outcomes.size)
        assertEquals(listOf(stored("m1")), messages().map { it.id })
        assertEquals(1, unread())
        val shown = withTimeout(10_000) { chatEngine.subscribeMessageById(chatId(), stored("m1")).filterNotNull().first() }
        assertEquals(stored("m1"), shown.id)
    }

    /** The store decides from what it holds, so an edit of a message of the user is refused and writes nothing. */
    @Test
    fun anEditOfAMessageOfTheUserIsRefusedWithoutAWrite() = runBlocking {
        val mine = saveUserMessage("mine")

        val answer = updateFeed(
            """{ tag: "Edited", value: { messageId: "${mine.id}", body: { tag: "Text", value: { text: "theirs" } }, editedAt: 1700000000500n } }""",
        )

        assertEquals("NotOwner", answer)
        assertEquals(listOf(refused(HostChatUpdateFeedError.NOT_OWNER)), recorder.outcomes)
        assertEquals(listOf("mine"), messages().map { (it.content as ChatMessage.Content.Text).text })
    }

    @Test
    fun aChangeToAMessageTheRoomDoesNotHoldIsRefused() = runBlocking {
        assertEquals("UnknownMessage", updateFeed("""{ tag: "Deleted", value: { messageId: "nope" } }"""))

        assertEquals(listOf(refused(HostChatUpdateFeedError.UNKNOWN_MESSAGE)), recorder.outcomes)
        assertEquals(emptyList<ChatMessage>(), messages())
    }

    /** The core never sends an update again: a write whose answer is lost stays the one write. */
    @Test
    fun aWriteWhoseAnswerIsLostIsNotWrittenAgain() = runBlocking {
        recorder.loseNextAnswer = true

        assertEquals("HostFailure", post("m1", "once"))

        assertEquals(listOf<ChatFeedOutcome>(ChatFeedOutcome.Applied), recorder.outcomes)
        assertEquals(listOf("once"), messages().map { (it.content as ChatMessage.Content.Text).text })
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

    private fun post(messageId: String, text: String): String = updateFeed(
        """{ tag: "New", value: {
            messageId: "$messageId", origin: { participantId: "product" }, timestamp: 1700000000000n,
            body: { tag: "Text", value: { text: "$text" } }, status: "Sent", reactions: [], request: false,
        } }""",
    )

    private fun chatId(): ChatId = ProductChatIdParameter(roomId).toChatId(product.id.toChatExtensionId())

    private suspend fun messages(): List<ChatMessage> = chatMessages.getMessages(chatId(), decoder)

    // The id of a pushed message, written out in the format the core pins: `<chat key>/<message id>`.
    private fun stored(messageId: String) = "${ProductMessageIds.chatKey(chatId())}/$messageId"

    // The messages of the product that the user has not read.
    private suspend fun unread(): Int = messages().count { it.origin is ChatMessageOrigin.Extension && it.status == ChatMessage.Status.NEW }

    private suspend fun saveUserMessage(text: String): ChatMessage =
        ChatMessage.new(chatId = chatId(), content = ChatMessage.Content.Text(text), origin = ChatMessageOrigin.User)
            .also { save(it) }

    // As the chat screen saves a message of the user.
    private suspend fun save(message: ChatMessage) {
        chatMessages.saveMessage(message, decoder, placement = ChatMessagePlacement.Latest)
    }

    /**
     * The product chat bridge as the core reaches it, with the answer of every `updateFeed` the core made, in order. It
     * decides nothing and changes no answer. A test can hold the next updates at a [Rendezvous] until they have all
     * arrived, and lose the answer of the next update after the store applied it.
     */
    private class RecordingChatBridge(private val real: ChatHostBridge) : ChatHostBridge by real {
        private val recorded = mutableListOf<ChatFeedOutcome>()

        @Volatile var loseNextAnswer = false

        @Volatile var rendezvous: Rendezvous? = null

        val outcomes: List<ChatFeedOutcome> get() = synchronized(recorded) { recorded.toList() }

        override suspend fun updateFeed(roomId: String, update: ChatFeedUpdate, persist: Boolean): ChatFeedOutcome {
            rendezvous?.let { if (!it.arrive()) throw HostRejection.Rejected("the other updates did not reach the bridge") }
            val outcome = real.updateFeed(roomId, update, persist)
            synchronized(recorded) { recorded += outcome }
            if (loseNextAnswer) {
                loseNextAnswer = false
                throw HostRejection.Rejected("the answer of the update was lost")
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

        private fun refused(error: HostChatUpdateFeedError) = ChatFeedOutcome.Refused(error)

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
