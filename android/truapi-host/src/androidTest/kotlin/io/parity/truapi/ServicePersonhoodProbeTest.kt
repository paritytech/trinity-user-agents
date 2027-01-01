package io.parity.truapi

import android.app.Instrumentation
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import cash.z.ecc.android.bip39.Mnemonics.MnemonicCode
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.BundledStack
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.HostCoreStorage
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.InstallationStatus
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import uniffi.truapi.RemotePermission
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerLaunch
import uniffi.truapi.WsBridgeEndpoint
import java.io.File
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/** Runs the locally seeded Lite member through the real Android JNI host and product SDK. */
@RunWith(AndroidJUnit4::class)
class ServicePersonhoodProbeTest {
    @Test
    fun serviceEnrollmentIsPurposeBound() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.context
        val arguments = InstrumentationRegistry.getArguments()
        val directory = File(context.filesDir, FIXTURE).apply { mkdirs() }
        val proofOutput = File(directory, "proof.json")
        val foreignOutput = File(directory, "foreign-product-proof.json")
        for (output in listOf(proofOutput, foreignOutput)) {
            check(!output.exists() || output.delete()) { "Could not remove a previous probe result" }
        }

        fun publicHex(name: String): String = requireNotNull(arguments.getString(name)) {
            "Pass the public $name argument"
        }.also { require(HEX_32.matches(it)) { "Expected 32 bytes for $name" } }
        val request = JSONObject()
            .put("nonce", publicHex("nonce"))
            .put("expiresAt", requireNotNull(arguments.getString("expiresAt")?.toULongOrNull()) {
                "Pass expiry as public decimal Unix seconds"
            }.toString())
            .put("certificateRequestDigest", publicHex("certificateRequestDigest"))

        fun asset(name: String) = context.assets.open("$FIXTURE/$name").use { it.readBytes() }
        val stack = BundledStack(config = asset("stack.build.json"), descriptor = asset("stack.json"))
        val services = stack.launchServices(databaseDirectory = null)
        val people = services.chains.single { it.role == "People" }
        assertTrue("Signed Paseo Next stack lacks a People WSS endpoint", people.rpc.any { it.startsWith("wss://") })
        val chains = CoreChainConnections(resolver = { genesis ->
            services.chains.firstOrNull { it.genesisHash.contentEquals(genesis) }
                ?.rpc.orEmpty().filter { it.startsWith("wss://") }
        })
        val bridge = ProbeBridge(chains)
        val driver = ProductDriver(instrumentation, asset("probe.js").decodeToString())
        val database = kotlin.io.path.createTempDirectory(context.cacheDir.toPath(), FIXTURE).toFile()
        val config = HostRuntimeConfig(
            hostName = "zroute Android test host",
            stack = stack,
            databaseDirectory = database.absolutePath,
            installationStatus = InstallationStatus.Active,
            launchServices = services,
        )
        try {
            CoreRemoteConfigStore.open(storage = null).use { remoteConfig ->
                TrUAPIHostRuntime(bridge, config, remoteConfig, NoWorkers).use { runtime ->
                    chains.attach(runtime::notifyChainResponse, runtime::notifyChainClosed)
                    try {
                        val entropy = consumeMnemonic(File(directory, "lite.mnemonic"))
                        try {
                            runtime.activateLocalSession(entropy, arguments.getString("liteUsername"))
                        } finally {
                            entropy.fill(0)
                        }
                        val proof = driver.open(runtime, bridge, PRODUCT) { app ->
                            val legacy = app.call("legacy", legacyRequest(people.genesisHash))
                            assertEquals("Old foreign key must still refuse", "NotAllowlisted", legacy.outcome)
                            assertTrue("Old foreign key prompted for consent", bridge.reviewProducts.isEmpty())
                            assertFalse("Old foreign key returned proof bytes", legacy.value.has("proof"))

                            bridge.allowNext.set(PRODUCT)
                            val approved = app.call("enroll", request).proof()
                            assertEquals(listOf(PRODUCT), bridge.reviewProducts.toList())

                            // Same execution and request: an earlier approval must not carry over.
                            val denied = app.call("enroll", request)
                            assertEquals("One-shot review denial", "Rejected", denied.outcome)
                            assertFalse("Denied call returned proof bytes", denied.value.has("proof"))
                            assertEquals(listOf(PRODUCT, PRODUCT), bridge.reviewProducts.toList())
                            approved
                        }
                        val foreign = driver.open(runtime, bridge, WRONG_PRODUCT) { app ->
                            bridge.allowNext.set(WRONG_PRODUCT)
                            app.call("enroll", request).proof()
                        }
                        assertEquals(listOf(PRODUCT, PRODUCT, WRONG_PRODUCT), bridge.reviewProducts.toList())
                        assertEquals("Unexpected review or grant requested", 0, bridge.otherReviews.get())
                        // The host runner submits the wrong-product proof first, then the correct one,
                        // to verify isolation against the gateway over this very same challenge.
                        proofOutput.writeText(proof.toString())
                        foreignOutput.writeText(foreign.toString())
                    } finally {
                        chains.detach()
                        chains.closeAll()
                    }
                }
            }
        } finally {
            database.deleteRecursively()
        }
    }

    private fun legacyRequest(peopleGenesis: ByteArray): JSONObject {
        fun index(value: Int) = JSONObject().put("tag", "Index").put("value", value)
        return JSONObject()
            .put("keyHandle", JSONObject().put("dotNsIdentifier", "peopl.paseo").put("derivationIndex", index(1)))
            .put("context", JSONObject().put("productId", PRODUCT).put("suffix", index(0)))
            .put("ringLocation", JSONObject().put("chainId", "0x${peopleGenesis.toHexString()}")
                .put("junctions", JSONArray().put(JSONObject().put("tag", "CollectionId")
                    .put("value", "0x${LITE_COLLECTION.encodeToByteArray().toHexString()}"))))
            .put("message", "0x01")
    }

    private companion object {
        const val FIXTURE = "zroute-personhood"
        const val PRODUCT = "zroute.paseo"
        const val WRONG_PRODUCT = "zroute-wrong.paseo"
        const val LITE_COLLECTION = "pop:polkadot.network/people-lite"
        val HEX_32 = Regex("0x[0-9a-fA-F]{64}")
    }
}

/** The phrase is delivered only through app-private storage and consumed once. */
private fun consumeMnemonic(file: File): ByteArray {
    check(file.isFile) { "Seed the app-private zroute-personhood/lite.mnemonic first" }
    val bytes = try {
        file.readBytes()
    } finally {
        check(file.delete()) { "Could not remove the private Lite fixture" }
    }
    val length = bytes.indexOfLast { it.toInt() > 32 } + 1
    val phrase = CharArray(length) { bytes[it].toInt().toChar() }
    bytes.fill(0)
    try {
        return MnemonicCode(phrase).toEntropy()
    } catch (_: Exception) {
        // Decoder failures can contain a bad word; never include that cause in instrumentation output.
        throw AssertionError("Invalid private Lite BIP-39 fixture")
    } finally {
        phrase.fill('\u0000')
    }
}

private class ProbeBridge(private val chains: CoreChainConnections) : HostBridge {
    val allowNext = AtomicReference<String?>()
    val reviewProducts = CopyOnWriteArrayList<String>()
    val otherReviews = AtomicInteger()
    private val memory = ProbeStorage()
    override val storage: HostStorage = memory
    override val coreStorage: HostCoreStorage = memory

    override suspend fun navigateTo(url: String) = Unit
    override suspend fun featureSupported(request: HostFeatureSupportedRequest) = false
    override suspend fun devicePermission(product: ProductExecutionConfig, request: HostDevicePermissionRequest) =
        PermissionDecision.DENY
    override suspend fun remotePermission(product: ProductExecutionConfig, request: RemotePermission) =
        PermissionDecision.DENY

    override suspend fun confirmUserAction(review: UserConfirmationReview): Boolean {
        if (review !is UserConfirmationReview.ServicePersonhoodProof) {
            otherReviews.incrementAndGet()
            return false
        }
        val product = review.v1.productId.value
        reviewProducts.add(product)
        return allowNext.getAndSet(null) == product
    }

    override suspend fun confirmPermission(review: UserConfirmationReview): PermissionDecision {
        otherReviews.incrementAndGet()
        return PermissionDecision.DENY
    }

    override fun chainConnect(genesisHash: ByteArray) = chains.connect(genesisHash)
    override fun chainSend(connectionId: UInt, request: String) = chains.send(connectionId, request)
    override fun chainClose(connectionId: UInt) = chains.close(connectionId)
}

private class ProbeStorage : HostStorage, HostCoreStorage {
    private val product = ConcurrentHashMap<String, ByteArray>()
    private val core = ConcurrentHashMap<List<Byte>, ByteArray>()
    override suspend fun read(key: String): ByteArray? = product[key]
    override suspend fun write(key: String, value: ByteArray) { product[key] = value }
    override suspend fun clear(key: String) { product.remove(key) }
    override suspend fun keys(prefix: String) = product.keys.filter { it.startsWith(prefix) }
    override fun read(key: ByteArray): ByteArray? = core[key.toList()]
    override fun write(key: ByteArray, value: ByteArray) { core[key.toList()] = value }
    override fun clear(key: ByteArray) { core.remove(key.toList()) }
}

private object NoWorkers : WorkerEngine, WorkerLaunch {
    override fun start(attempt: WorkerAttempt): WorkerLaunch = this
    override fun stop() = Unit
}

/** A real product WebView speaking SCALE through the module's authenticated localhost bridge. */
private class ProductDriver(private val instrumentation: Instrumentation, private val probeScript: String) {
    private val container = ContainerScriptBundle.load(instrumentation.targetContext)
    private val clientSdk = instrumentation.context.assets.open("truapi-test-sdk.js")
        .bufferedReader().use { it.readText() }

    fun <T> open(runtime: TrUAPIHostRuntime, bridge: HostBridge, product: String, run: (ProductPage) -> T): T {
        val id = ProductId.parse(product).getOrThrow()
        return runtime.openAppExecution(bridge, id).use { execution ->
            ProductPage(instrumentation).use { page ->
                page.load(execution.startWsBridge(), "$container\n$clientSdk\n$probeScript")
                run(page)
            }
        }
    }
}

private class ProductPage(private val instrumentation: Instrumentation) : AutoCloseable {
    private val reports = ProbeReports()
    private lateinit var webView: WebView

    fun load(endpoint: WsBridgeEndpoint, scripts: String) {
        val bootstrap = LocalhostBridgeBootstrap.script(endpoint.port, endpoint.token)
        instrumentation.runOnMainSync {
            webView = WebView(instrumentation.targetContext)
            webView.settings.javaScriptEnabled = true
            webView.addJavascriptInterface(reports, "probeReports")
            webView.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, url: String) {
                    view.evaluateJavascript("$bootstrap\n$scripts", null)
                }
            }
            webView.loadDataWithBaseURL("http://127.0.0.1/", "<!doctype html>", "text/html", "UTF-8", null)
        }
        assertEquals("The local WebView must load the shipped product SDK", true, reports.ready.poll(10, TimeUnit.SECONDS))
    }

    fun call(method: String, request: JSONObject): WireReply {
        instrumentation.runOnMainSync {
            webView.evaluateJavascript("window.personhoodProbe('$method', $request)", null)
        }
        val response = checkNotNull(reports.replies.poll(80, TimeUnit.SECONDS)) { "Timed out awaiting $method over JNI" }
        return WireReply(JSONObject(response))
    }

    override fun close() {
        if (::webView.isInitialized) instrumentation.runOnMainSync { webView.destroy() }
    }
}

private class ProbeReports {
    val ready = ArrayBlockingQueue<Boolean>(1)
    val replies = ArrayBlockingQueue<String>(1)
    @JavascriptInterface fun ready(available: Boolean) { ready.offer(available) }
    @JavascriptInterface fun report(response: String) { replies.offer(response) }
}

private class WireReply(val value: JSONObject) {
    val outcome: String get() = value.getString("outcome")

    fun proof(): JSONObject {
        assertEquals("Expected an approved Lite proof", "Ok", outcome)
        val proof = value.getString("proof")
        assertTrue("Expected a wire-encoded Lite proof", proof.matches(Regex("0x[0-9a-fA-F]{1570}")))
        val index = value.getLong("ringIndex")
        val revision = value.getLong("ringRevision")
        assertTrue("Expected u32 ring metadata", index in 0..0xffff_ffffL && revision in 0..0xffff_ffffL)
        return JSONObject().put("proof", proof).put("ringIndex", index).put("ringRevision", revision)
    }
}
