package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import android.content.pm.PackageInfo
import io.mockk.coEvery
import io.mockk.coVerifyOrder
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.slot
import io.mockk.unmockkObject
import io.mockk.verify
import io.parity.truapi.LightClient
import io.paritytech.polkadotapp.common.BuildConfig
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.WorkerCrashes
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.BundledStack
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.HostCallbacks
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.NativeRuntimeConfigException
import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.ProductId
import uniffi.truapi.Stack
import uniffi.truapi.UserConfirmationReview
import java.io.File
import java.util.Base64

class TrUAPIHostRuntimeProviderTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val callbacks = slot<HostCallbacks>()
    private val runtimeConfig = slot<HostRuntimeConfig>()
    private val remoteConfigStore = slot<CoreRemoteConfigStore>()
    private val nativeRuntime = mockk<NativeTrUApiHostRuntime>(relaxed = true)

    @Before
    fun captureRuntimeConfig() {
        mockkObject(NativeTrUApiHostRuntime.Companion)
        every {
            NativeTrUApiHostRuntime.withRuntimeConfig(capture(callbacks), capture(runtimeConfig), capture(remoteConfigStore), any())
        } returns nativeRuntime
    }

    @After
    fun restoreRuntimeFactory() = unmockkObject(NativeTrUApiHostRuntime.Companion)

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

    // The core derives the wallet's identities under the stack's TLD, while the app's own chains follow the build's
    // chain environment, so a build config that names another network's stack mints keys for that network. The core
    // opening the stack is what proves the config allows the reserved values a Polkadot stack names.
    @Test
    fun `starts the core on the stack of the build's chain environment`() = runTest {
        provider().runtime().getOrThrow()
        val stack = runtimeConfig.captured.stack
        Stack.openBundled(stack)

        val tld = when (TestnetEnvironment.fromNameOrDefault(BuildConfig.TESTNET_ENVIRONMENT)) {
            TestnetEnvironment.TESTNET -> "testnet"
            TestnetEnvironment.NIGHTLY -> "paseo"
            TestnetEnvironment.PRODUCTION -> "dot"
        }
        assertEquals(tld, stack.tld())
    }

    // Remote Config and the debug menu write to the store the app opened at launch. A runtime given another one
    // would read values that nothing sets.
    @Test
    fun `hands the runtime the Remote Config store the rest of the app reads and writes`() = runTest {
        val appStore = mockk<CoreRemoteConfigStore>()

        provider(remoteConfigStore = appStore).runtime().getOrThrow()

        assertSame(appStore, remoteConfigStore.captured)
    }

    @Test
    fun `a failed database open retries with the same Remote Config store`() = runTest {
        val appStore = mockk<CoreRemoteConfigStore>()
        val provider = provider(remoteConfigStore = appStore)
        every {
            NativeTrUApiHostRuntime.withRuntimeConfig(any(), capture(runtimeConfig), appStore, any())
        } throws NativeRuntimeConfigException.DatabaseUnavailable("unavailable") andThen nativeRuntime

        assertTrue(provider.runtime().exceptionOrNull() is NativeRuntimeConfigException.DatabaseUnavailable)
        provider.runtime().getOrThrow()

        assertEquals(tempFolder.root.resolve("truapi").absolutePath, runtimeConfig.captured.databaseDirectory)
    }

    // The core reads Remote Config from the store from its first call on. Started on a store the app has not filled
    // yet, it would draw the first Pocket card without materials, whatever the device holds.
    @Test
    fun `starts the runtime only once the store holds the values the device has`() = runTest {
        val remoteConfigService = mockk<RemoteConfigService>(relaxUnitFun = true)

        provider(remoteConfigService = remoteConfigService).runtime().getOrThrow()

        coVerifyOrder {
            remoteConfigService.awaitActivatedValues()
            NativeTrUApiHostRuntime.withRuntimeConfig(any(), any(), any(), any())
        }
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

    /** The sheet that started a pairing is on screen already, so the core's question must not open a second one. */
    @Test
    fun `a pairing is confirmed on the screen that started it`() = runTest {
        val pendingPairing = PendingHostPairing()
        provider(confirmationLauncher = mockk(), pendingPairing = pendingPairing).runtime().getOrThrow()
        val review = PairHostReview(
            peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
            metadata = PairingProposalMetadata(null, null, null, null, null),
        )

        val asked = mutableListOf<PairHostReview>()
        val sheet = PendingHostPairing.Pairing({ asked += it; true }, StalenessReportCollector.NoOp)

        val approved = pendingPairing.during(sheet) {
            callbacks.captured.confirmUserAction(UserConfirmationReview.PairHost(review))
        }

        assertEquals(true to listOf(review), approved to asked)
    }

    private fun BundledStack.tld(): String {
        val envelope = Json.parseToJsonElement(descriptor.decodeToString()).jsonObject
        val payload = Base64.getDecoder().decode(envelope.getValue("payload").jsonPrimitive.content)
        return Json.parseToJsonElement(payload.decodeToString()).jsonObject.getValue("tld").jsonPrimitive.content
    }

    private fun TestScope.provider(
        confirmationLauncher: TrUAPIConfirmationLauncher = mockk(relaxed = true),
        pendingPairing: PendingHostPairing = PendingHostPairing(),
        remoteConfigStore: CoreRemoteConfigStore = mockk(),
        remoteConfigService: RemoteConfigService = mockk(relaxUnitFun = true),
    ) = TrUAPIHostRuntimeProvider(
        context = context(),
        chainDirectory = mockk(relaxed = true),
        lightClient = LightClient(storage = mockk(), chains = emptySet()),
        localSessionSource = mockk { coEvery { resolve() } returns Result.failure(IllegalStateException()) },
        accountRepository = mockk { every { walletAccountFlow() } returns emptyFlow() },
        encryptedPreferences = mockk(relaxed = true),
        confirmationLauncher = confirmationLauncher,
        pendingPairing = pendingPairing,
        pairedHostSlots = mockk(),
        appLifecycleObserver = mockk { every { subscribe() } returns emptyFlow() },
        networkStateService = mockk { every { defaultNetwork } returns MutableStateFlow(null) },
        contactsBridge = mockk { every { observeContacts() } returns emptyFlow() },
        fundingBridge = mockk(relaxed = true),
        fundingProviders = mockk(relaxed = true),
        paymentPlatforms = mockk(relaxed = true),
        scannerBridge = mockk(),
        installations = mockk(),
        coreEventLogger = CoreEventLogger(sink = { _, _, _, _ -> }, breadcrumbs = { _, _, _ -> }),
        deviceKeyHandOver = mockk { every { keyToHandOver() } returns null },
        remoteConfigStore = { remoteConfigStore },
        remoteConfigService = remoteConfigService,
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
}
