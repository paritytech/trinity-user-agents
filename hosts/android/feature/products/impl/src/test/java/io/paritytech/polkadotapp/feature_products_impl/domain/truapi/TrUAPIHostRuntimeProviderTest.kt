package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import android.content.pm.PackageInfo
import android.security.NetworkSecurityPolicy
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.mockkStatic
import io.mockk.slot
import io.mockk.unmockkObject
import io.mockk.unmockkStatic
import io.mockk.verify
import io.parity.truapi.LightClient
import io.paritytech.polkadotapp.common.BuildConfig
import io.paritytech.polkadotapp.common.data.app.AppLifecycleState
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.WorkerCrashes
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.BundledStack
import uniffi.truapi.HostCallbacks
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.ProductId
import uniffi.truapi.Stack
import uniffi.truapi.StackServices
import java.io.File
import java.util.Base64
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class TrUAPIHostRuntimeProviderTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val callbacks = slot<HostCallbacks>()
    private val runtimeConfig = slot<HostRuntimeConfig>()
    private val nativeRuntime = mockk<NativeTrUApiHostRuntime>(relaxed = true)
    private val node = MockWebServer()

    @Before
    fun captureRuntimeConfig() {
        mockkObject(NativeTrUApiHostRuntime.Companion)
        every { NativeTrUApiHostRuntime.withRuntimeConfig(capture(callbacks), capture(runtimeConfig), any()) } returns nativeRuntime
    }

    @After
    fun restoreRuntimeFactory() = unmockkObject(NativeTrUApiHostRuntime.Companion)

    @After
    fun stopNode() {
        node.close()
        unmockkStatic(NetworkSecurityPolicy::class)
    }

    @Test
    fun `reports the installed version and build so products can tell host builds apart`() = runTest {
        provider().runtime().getOrThrow()

        assertEquals("1.0.0 (1022)", runtimeConfig.captured.hostVersion)
    }

    // Products open through the runtime this hands out, so the core must already have the funding callbacks: a product
    // asking for funding before them would be told the host does not support it.
    @Test
    fun `installs the funding callbacks before handing the runtime out`() = runTest {
        provider().runtime().getOrThrow()

        verify(exactly = 1) { nativeRuntime.setFundingCallbacks(any()) }
    }

    // Without the stack callbacks the core never fetches a newer descriptor, so after a chain wipe it refuses the new
    // chains until a new build ships.
    @Test
    fun `follows the descriptor the stack's operator publishes`() = runTest {
        provider().runtime().getOrThrow()

        verify(exactly = 1) { nativeRuntime.setStackCallbacks(any()) }
    }

    // The published descriptor may have moved while the app was away, as after a chain wipe. The core fetches on its
    // own schedule from the start, so the state the app starts in asks for nothing.
    @Test
    fun `fetches the stack's descriptor each time the app returns to the foreground`() = runTest {
        val lifecycle = MutableStateFlow(AppLifecycleState.FOREGROUND)
        provider(lifecycle = lifecycle).runtime().getOrThrow()
        runCurrent()

        lifecycle.value = AppLifecycleState.BACKGROUND
        runCurrent()
        lifecycle.value = AppLifecycleState.FOREGROUND
        runCurrent()
        lifecycle.value = AppLifecycleState.BACKGROUND
        runCurrent()

        verify(exactly = 1) { nativeRuntime.refreshStack() }
    }

    // The core derives the wallet's identities under the stack's TLD, while the app's own chains follow the build's
    // chain environment, so a build config that names another network's stack mints keys for that network. The core
    // opening the stack is what proves the config allows the reserved values a Polkadot stack names. The app takes its
    // TLD from the opened stack's network suffix, so that has to name the same TLD.
    @Test
    fun `starts the core on the stack of the build's chain environment`() = runTest {
        provider().runtime().getOrThrow()
        val stack = runtimeConfig.captured.stack
        val opened = Stack.openBundled(stack)

        val tld = when (TestnetEnvironment.fromNameOrDefault(BuildConfig.TESTNET_ENVIRONMENT)) {
            TestnetEnvironment.TESTNET -> "testnet"
            TestnetEnvironment.NIGHTLY -> "paseo"
            TestnetEnvironment.PRODUCTION -> "dot"
        }
        assertEquals(listOf(tld, tld), listOf(stack.tld(), opened.networkSuffix().decodeToString()))
    }

    // The core asks for a restart when the copy it starts from gives other services than the app's features run with,
    // which it can tell only from the services the app read.
    @Test
    fun `hands the core the services the app's features run with`() = runTest {
        val launched = StackServices(
            chains = emptyList(),
            hopNodes = emptyList(),
            dub = "https://dub.example/",
            turn = "https://turn.example/",
            ipfsGateway = "https://ipfs.example/ipfs/",
            dotnsContentResolver = ByteArray(20) { 0x11 },
            dotnsRegistry = null,
            accountDataStore = null,
            coinageInstance = 0u,
        )
        provider(stackServices = mockk { coEvery { services() } returns Result.success(launched) }).runtime().getOrThrow()

        assertEquals(launched, runtimeConfig.captured.launchServices)
    }

    /** The runtime's sheet must agree with a product's: see `ProductTrUAPIHostBridgeTest`. */
    @Test
    fun `a signature with no caller is titled with the signing account's product`() = runTest {
        val signer = ProductId.parse("signer.dot").getOrThrow()
        val asked = slot<TrUAPIConfirmation>()
        provider(confirmationLauncher = mockk { coEvery { awaitDecision(capture(asked)) } returns false })
            .runtime().getOrThrow()

        callbacks.captured.confirmUserAction(signRawReview(callingProductId = null, signer = signer))

        assertEquals(signer, asked.captured.requesterProductId)
    }

    // The core dials its chains as it boots, so a node can answer while the host is still installing its bridges. A
    // reply dropped there leaves the core's request unanswered until the socket times out, and dotNS fails with it.
    @Test
    fun `a node answering while the host installs its bridges reaches the core`() = runTest {
        mockkStatic(NetworkSecurityPolicy::class)
        every { NetworkSecurityPolicy.getInstance() } returns mockk { every { isCleartextTrafficPermitted(any()) } returns true }
        node.enqueue(MockResponse.Builder().webSocketUpgrade(echo).build())
        node.start()
        val genesisHash = ByteArray(32)
        val chains = TrUAPIChains(mapOf(genesisHash.hexKey() to listOf(node.url("/").toString().replaceFirst("http", "ws"))))
        val delivered = CountDownLatch(1)
        every { nativeRuntime.notifyChainResponse(any(), any()) } answers { delivered.countDown() }
        var answeredDuringInstall = false
        every { nativeRuntime.setContactsCallbacks(any()) } answers {
            val connectionId = callbacks.captured.chainConnect(genesisHash)!!
            callbacks.captured.chainSend(connectionId, GENESIS_HASH_REQUEST)
            answeredDuringInstall = delivered.await(10, TimeUnit.SECONDS)
            callbacks.captured.chainClose(connectionId)
            true
        }

        provider(chainDirectory = mockk { coEvery { resolve() } returns chains }).runtime().getOrThrow()

        assertTrue(answeredDuringInstall)
    }

    private val echo = object : WebSocketListener() {
        override fun onMessage(webSocket: WebSocket, text: String) {
            webSocket.send(text)
        }

        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
            webSocket.close(code, null)
        }
    }

    private fun BundledStack.tld(): String {
        val envelope = Json.parseToJsonElement(descriptor.decodeToString()).jsonObject
        val payload = Base64.getDecoder().decode(envelope.getValue("payload").jsonPrimitive.content)
        return Json.parseToJsonElement(payload.decodeToString()).jsonObject.getValue("tld").jsonPrimitive.content
    }

    private fun TestScope.provider(
        chainDirectory: TrUAPIChainDirectory = mockk(relaxed = true),
        confirmationLauncher: TrUAPIConfirmationLauncher = mockk(relaxed = true),
        lifecycle: Flow<AppLifecycleState> = emptyFlow(),
        stackServices: StackServicesProvider = mockk { coEvery { services() } returns Result.failure(IllegalStateException()) },
    ) = TrUAPIHostRuntimeProvider(
        context = context(),
        chainDirectory = chainDirectory,
        lightClient = LightClient(storage = mockk(), chains = emptySet()),
        localSessionSource = mockk { coEvery { resolve() } returns Result.failure(IllegalStateException()) },
        accountRepository = mockk { every { walletAccountFlow() } returns emptyFlow() },
        encryptedPreferences = mockk(relaxed = true),
        confirmationLauncher = confirmationLauncher,
        appLifecycleObserver = mockk { every { subscribe() } returns lifecycle },
        networkStateService = mockk { every { defaultNetwork } returns MutableStateFlow(null) },
        contactsBridge = mockk { every { observeContacts() } returns emptyFlow() },
        fundingBridge = mockk(relaxed = true),
        fundingProviders = mockk(relaxed = true),
        paymentPlatforms = mockk(relaxed = true),
        scannerBridge = mockk(),
        stackBridge = mockk(relaxed = true),
        stackServices = stackServices,
        installations = mockk(),
        extensionVersions = mockk(),
        coreEventLogger = CoreEventLogger(sink = { _, _, _, _ -> }, breadcrumbs = { _, _, _ -> }),
        deviceKeyHandOver = mockk { every { keyToHandOver() } returns null },
        materialsSwitch = mockk(relaxed = true),
        webViewWorkerHost = { mockk(relaxed = true) },
        workerCrashes = WorkerCrashes(),
        dispatchers = testDispatchers(),
    )

    private fun context(): Context {
        val packageInfo = mockk<PackageInfo> { every { longVersionCode } returns 1022L }
        packageInfo.versionName = "1.0.0"
        return mockk {
            every { packageName } returns "io.parity.polkadotapp"
            every { packageManager.getPackageInfo("io.parity.polkadotapp", 0) } returns packageInfo
            every { noBackupFilesDir } returns tempFolder.root
            // The stack assets this build type ships, so a stack missing from them fails here rather than at launch.
            every { assets.open(any()) } answers {
                File(System.getProperty("truapi.stackAssets"), firstArg<String>()).inputStream()
            }
        }
    }

    private companion object {
        const val GENESIS_HASH_REQUEST = """{"jsonrpc":"2.0","id":1,"method":"chainSpec_v1_genesisHash","params":[]}"""
    }
}
