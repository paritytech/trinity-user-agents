package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import dagger.Lazy
import dagger.hilt.android.qualifiers.ApplicationContext
import io.parity.truapi.CoreChainConnections
import io.parity.truapi.HostBridge
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.parity.truapi.LightClient
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.common.data.app.AppLifecycleState
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.network.NetworkStateService
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_coinage_api.domain.service.CurrentInstallationProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.CoreDurableRecoveryWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.WebViewWorkerHost
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.WorkerCrashes
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import timber.log.Timber
import uniffi.truapi.AuthState
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.ExtensionVersionMap
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostLocalStorageReadException
import uniffi.truapi.HostNavigateToException
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.InstallationStatus
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import uniffi.truapi.RemotePermission
import uniffi.truapi.UserConfirmationReview
import java.io.File
import java.util.concurrent.atomic.AtomicReference
import javax.inject.Inject
import javax.inject.Provider
import javax.inject.Singleton

/**
 * Vends the one process-wide [TrUAPIHostRuntime]. Product executions open off
 * it and share its authentication session and core services, so it is built
 * lazily on first use and kept for the life of the process.
 */
@Singleton
class TrUAPIHostRuntimeProvider @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val chainDirectory: TrUAPIChainDirectory,
    private val lightClient: LightClient,
    private val localSessionSource: TrUAPILocalSessionSource,
    private val accountRepository: AccountRepository,
    private val encryptedPreferences: EncryptedPreferences,
    private val confirmationLauncher: TrUAPIConfirmationLauncher,
    private val appLifecycleObserver: AppLifecycleObserver,
    private val networkStateService: NetworkStateService,
    private val contactsBridge: AppContactsHostBridge,
    private val fundingBridge: AppFundingHostBridge,
    private val fundingProviders: TrUAPIFundingProviders,
    private val paymentPlatforms: TrUAPIPaymentPlatforms,
    private val scannerBridge: TrUAPIProductScans,
    private val installations: CurrentInstallationProvider,
    private val extensionVersions: TrUAPIExtensionVersions,
    private val coreEventLogger: CoreEventLogger,
    private val deviceKeyHandOver: TrUAPIDeviceKeyHandOver,
    private val remoteConfigStore: Lazy<CoreRemoteConfigStore>,
    private val remoteConfigService: RemoteConfigService,
    private val webViewWorkerHost: Provider<WebViewWorkerHost>,
    private val workerCrashes: WorkerCrashes,
    dispatchers: CoroutineDispatchers,
) {
    private val scope = CoroutineScope(SupervisorJob() + dispatchers.computation)
    private val bootMutex = Mutex()
    @Volatile private var boot: Deferred<Result<TrUAPIHostRuntime>>? = null
    private val sessionMutation = Mutex()
    private val revision = MutableStateFlow(0L)
    val sessionRevision: StateFlow<Long> = revision.asStateFlow()

    @Volatile internal var sessionOwner: Long? = null
        private set

    internal suspend fun <T> withSessionMutation(block: suspend () -> T): T =
        sessionMutation.withLock { block() }

    private val authState = MutableStateFlow<AuthState>(AuthState.Disconnected)

    /** Core-owned session state. Nothing consumes it yet; see [HostBridge.authStateChanged]. */
    val sessionState: StateFlow<AuthState> = authState.asStateFlow()

    // Resolved once when the runtime boots: the core asks for chains on its
    // dispatcher thread, where a suspending registry lookup is not allowed.
    private val cachedChains = AtomicReference(EMPTY_CHAINS)

    private val chainConnections = CoreChainConnections(
        resolver = { genesisHash -> cachedChains.get().endpoints[genesisHash.hexKey()].orEmpty() },
        lightClient = lightClient,
    )

    /**
     * Boots in the provider's own scope, not the caller's: a product closing
     * mid-boot must not abandon a half-built runtime, which would leak the
     * native handle and let the next product boot a second one. A failed boot
     * is forgotten so the next caller retries.
     */
    suspend fun runtime(): Result<TrUAPIHostRuntime> {
        val pending = bootMutex.withLock {
            boot ?: scope.async { build().onSuccess(::wire) }.also { boot = it }
        }
        return pending.await().onFailure {
            bootMutex.withLock { if (boot === pending) boot = null }
        }
    }

    /** The runtime if it has booted, for a caller that cannot wait for the boot. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun currentRuntime(): TrUAPIHostRuntime? =
        boot?.takeIf { it.isCompleted && !it.isCancelled }?.getCompleted()?.getOrNull()

    private suspend fun build(): Result<TrUAPIHostRuntime> = runCatching {
        val owner = accountRepository.getWalletAccount().id
        val handedOverKey = deviceKeyHandOver.keyToHandOver()
        val config = buildRuntimeConfig(handedOverKey)
        cachedChains.set(chainDirectory.resolve())
        // The core reads Remote Config from the store from its first call on.
        remoteConfigService.awaitActivatedValues()
        val remoteConfig = remoteConfigStore.get()
        check(accountRepository.getWalletAccount().id == owner) { "Wallet changed while booting runtime" }
        TrUAPIHostRuntime(HostRuntimeBridge(), config, remoteConfig, webViewWorkerHost.get()).also {
            sessionOwner = owner
            if (handedOverKey != null) deviceKeyHandOver.forgetHandedOverKey()
        }
    }

    private fun wire(runtime: TrUAPIHostRuntime) {
        // Before any product execution opens, so a product never sees the
        // window where the host lists no contacts or answers payments or funding unsupported.
        runtime.setContacts(contactsBridge)
        paymentPlatforms.install(runtime)
        runtime.setFunding(fundingBridge)
        fundingProviders.install(runtime, scope)
        runtime.setScanner(scannerBridge)
        observeContacts(runtime)
        chainConnections.attach(
            onResponse = runtime::notifyChainResponse,
            onClosed = runtime::notifyChainClosed,
        )
        observeAppLifecycle()
        scope.closeChainSocketsOnNetworkSwitch(networkStateService, chainConnections)
        observeWalletAccount(runtime)
    }

    private suspend fun buildRuntimeConfig(deviceEncryptionKey: ByteArray?): HostRuntimeConfig {
        // Booting without a session is the pre-session behaviour: products load
        // and every signing call fails. Worth degrading to rather than refusing
        // every product outright.
        val localSession = localSessionSource.resolve()
            .logFailure("TrUAPI local session unavailable; booting the host runtime without one")
            .getOrNull()

        return HostRuntimeConfig(
            hostName = HOST_NAME,
            hostVersion = hostVersion(),
            stack = TrUAPIStack.bundled(context),
            localSessionSecret = localSession?.secret,
            localSessionLiteUsername = localSession?.liteUsername,
            databaseDirectory = truapiDatabaseDirectory(context).apply { mkdirs() }.absolutePath,
            // The app does not report its installation status to the core yet. Any other status would block purse calls.
            installationStatus = InstallationStatus.Active,
            deviceEncryptionKey = deviceEncryptionKey,
        )
    }

    private fun hostVersion(): String {
        val packageInfo = context.packageManager.getPackageInfo(context.packageName, 0)
        return "${packageInfo.versionName.orEmpty()} (${packageInfo.longVersionCode})"
    }

    private fun observeContacts(runtime: TrUAPIHostRuntime) {
        scope.launch {
            contactsBridge.contactRemovals().collect { runtime.notifyContactsChanged() }
        }
    }

    // The session is derived from the wallet's entropy, so a wallet switch
    // would otherwise leave every product signing for the previous wallet.
    private fun observeWalletAccount(runtime: TrUAPIHostRuntime) {
        scope.launch {
            accountRepository.walletAccountFlow()
                .map { it.id }
                .distinctUntilChanged()
                .collect { owner ->
                    sessionMutation.withLock {
                        if (sessionOwner == owner) return@withLock
                        revision.value += 1
                        sessionOwner = null
                        runtime.disconnect()
                        localSessionSource.resolve()
                            .mapCatching { session ->
                                check(accountRepository.getWalletAccount().id == owner) { "Wallet changed" }
                                runtime.activateLocalSession(session.secret, session.liteUsername)
                                sessionOwner = owner
                            }
                            .logFailure("TrUAPI local session could not follow the wallet switch")
                    }
                }
        }
    }

    private fun observeAppLifecycle() {
        scope.launch {
            appLifecycleObserver.subscribe().collect { state ->
                // closeAll reports each connection back to the core, so it
                // evicts them and re-dials chainConnect on next use. Sockets do
                // not idle in background and recover on foreground.
                if (state == AppLifecycleState.BACKGROUND) chainConnections.closeAll()
            }
        }
    }

    /**
     * Serves the signing runtime only: core storage, auth state, signing-side
     * chain access and the confirmations SSO raises. Product-scoped calls have
     * no product here and fail closed, as they do on iOS.
     */
    private inner class HostRuntimeBridge : HostBridge {
        override val storage: HostStorage = HostLevelStorage

        override val coreStorage: HostCoreStorage = EncryptedHostCoreStorage(encryptedPreferences)

        private val encryptedStorage = EncryptedHostValues(encryptedPreferences)

        override suspend fun clearProductStorage(productId: ProductId) {
            val prefix = "${productStorageNamespace(productId)}/"
            encryptedPreferences.keysStartingWith(prefix).forEach(encryptedPreferences::removeKeyCommitted)
        }

        override fun onCoreLog(marker: String, detail: String) {
            logCoreLine(marker, detail)
        }

        override fun onCoreEvent(marker: String, attributes: List<CoreAttribute>) {
            coreEventLogger.log(marker, attributes)
        }

        override fun workerCrashing(productId: ProductId, crashes: UInt) {
            Timber.w("TrUAPI worker for %s crashed %d times in a row", productId, crashes.toInt())
            workerCrashes.report(productId)
        }

        // A run returns by itself once nothing is live, so `false` needs no action.
        override fun durableWorkChanged(pending: Boolean) {
            if (pending) CoreDurableRecoveryWorker.enqueue(context)
        }

        // Item keys derived under an installation that is not registered yet could not be recovered from the seed.
        override suspend fun currentInstallation(): ByteArray =
            installations.awaitBackedUp().getOrThrow().value.value

        override suspend fun encryptedStorageRead(key: ByteArray): ByteArray? = encryptedStorage.read(key)

        override suspend fun encryptedStorageWrite(key: ByteArray, value: ByteArray) =
            encryptedStorage.write(key, value)

        override suspend fun encryptedStorageDelete(key: ByteArray) = encryptedStorage.delete(key)

        override suspend fun navigateTo(url: String) {
            throw HostNavigateToException.Unknown("navigation unavailable at host level")
        }

        override suspend fun devicePermission(
            product: ProductExecutionConfig,
            request: HostDevicePermissionRequest,
        ): PermissionDecision =
            PermissionDecision.DENY

        override suspend fun remotePermission(
            product: ProductExecutionConfig,
            request: RemotePermission,
        ): PermissionDecision =
            PermissionDecision.DENY

        override suspend fun confirmUserAction(review: UserConfirmationReview): Boolean =
            confirmationLauncher.decide(review)

        override suspend fun featureSupported(request: HostFeatureSupportedRequest): Boolean =
            when (request) {
                is HostFeatureSupportedRequest.Chain -> cachedChains.get().canDial(request.genesisHash)
                is HostFeatureSupportedRequest.Materials -> false
            }

        override suspend fun transactionExtensionVersions(): ExtensionVersionMap =
            extensionVersions.resolve().getOrElse { throw it }

        override fun chainConnect(genesisHash: ByteArray): UInt? = chainConnections.connect(genesisHash)

        override fun chainSend(connectionId: UInt, request: String) =
            chainConnections.send(connectionId, request)

        override fun chainClose(connectionId: UInt) = chainConnections.close(connectionId)

        /**
         * Observed, not acted on. Rendering [AuthState.Pairing] as a pairing
         * sheet needs a core-driven session, and `HostRuntime<PairingHost>` is not
         * reachable from a native host yet (truapi#334, "Move SSO to the shared
         * Rust core"), so the core never reaches a state worth showing. iOS
         * stubs this the same way. Surfaced as state rather than a log line so
         * wiring the UI later is a subscription, not a rewrite.
         */
        override fun authStateChanged(state: AuthState) {
            authState.value = state
        }
    }

    private companion object {
        const val HOST_NAME = "Polkadot"
    }
}

/**
 * Where the core keeps its database, and the funding resume marker with it: under `noBackupFilesDir`, as a
 * durable-transaction ledger restored onto another device would act on transactions that already settled.
 */
internal fun truapiDatabaseDirectory(context: Context): File = context.noBackupFilesDir.resolve("truapi")

private object HostLevelStorage : HostStorage {
    override suspend fun read(key: String): ByteArray? = null

    override suspend fun write(key: String, value: ByteArray) = throw noProductScope()

    override suspend fun clear(key: String) = throw noProductScope()

    override suspend fun keys(prefix: String): List<String> = emptyList()

    private fun noProductScope() =
        HostLocalStorageReadException.Unknown("no product scope at host level")
}
