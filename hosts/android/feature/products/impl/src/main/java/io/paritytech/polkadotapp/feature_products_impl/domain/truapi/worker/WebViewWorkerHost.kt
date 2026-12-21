package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.flatten
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatSurfaces
import io.paritytech.polkadotapp.feature_products_impl.domain.jsRuntime.WebViewRuntime
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductScriptResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.scriptExecutor.WorkerScript
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductTrUAPIHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIBootstrapInstaller
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIChainDirectory
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ChatWebViewConfig
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ChatWebViewProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ChatWorkerNavigation
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import timber.log.Timber
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerLaunch
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.ProductId
import javax.inject.Inject

/** Creates and disposes each worker's hidden WebView on the main thread. */
class WebViewWorkerHost @Inject constructor(
    private val hostBridgeFactory: ProductTrUAPIHostBridge.Factory,
    private val chainDirectory: TrUAPIChainDirectory,
    private val scriptResolver: ProductScriptResolver,
    private val webViewProviderFactory: ChatWebViewProvider.Factory,
    private val bootstrapInstaller: TrUAPIBootstrapInstaller,
    private val chatSurfaces: ProductChatSurfaces,
    private val chatStoreAccess: ProductChatStoreAccess,
    private val navigation: ChatWorkerNavigation,
    dispatchers: CoroutineDispatchers,
) : WorkerEngine {
    private val main = CoroutineScope(SupervisorJob() + dispatchers.main)

    private class Launch(private val main: CoroutineScope) : WorkerLaunch {
        val scope = main.childScope()
        var runtime: WebViewRuntime? = null

        override fun stop() {
            scope.cancel()
            main.launch {
                runtime?.dispose()
                runtime = null
            }
        }
    }

    override fun start(attempt: WorkerAttempt): WorkerLaunch {
        val worker = Launch(main)
        worker.scope.launch {
            val productId = attempt.productId()
            val result = runCancellableCatching { boot(productId, attempt, worker) }.flatten()
            ensureActive()
            result.onSuccess { attempt.moduleStarted() }.onFailure { cause ->
                Timber.w(cause, "TrUAPI worker for %s failed to start", productId.value)
                attempt.failed(cause.message ?: cause.toString())
            }
        }
        return worker
    }

    private suspend fun boot(
        productId: ProductId,
        attempt: WorkerAttempt,
        worker: Launch,
    ): Result<Unit> {
        val script = scriptResolver.resolveWorker(productId).getOrElse { return Result.failure(it) }
        worker.scope.ensureActive()
        val workerScript = WorkerScript.of(script.scriptUrl)
        val provider = webViewProviderFactory.create(ChatWebViewConfig(productId, workerScript), worker.scope)
        val webViewRuntime = WebViewRuntime(provider)
        worker.runtime = webViewRuntime
        webViewRuntime.initialize()
        val installBootstrap = bootstrapInstaller.installerFor(setOf(workerScript.baseUrl), null)
        provider.addOnWebViewDestroyedListener {
            if (worker.scope.isActive) attempt.failed("WebView renderer exited")
        }
        val messaging = if (script.includesChat && chatStoreAccess.awaitStore() != null) chatSurfaces[productId] else null
        val execution = hostBridgeFactory.create(worker.scope).attachWorker(
            attempt,
            productId,
            chainDirectory.resolve(),
            navigation.policy(productId, worker.scope),
            messaging?.let { ProductChatHostBridge(productId, it) },
        ) { bootstrap -> provider.addWebViewSetup(installBootstrap(bootstrap)) }
            .getOrElse { return Result.failure(it) }
        messaging?.attach(execution)
        provider.useTrUAPIPermissions(execution)
        webViewRuntime.loadInitialPage()
        webViewRuntime.waitForReady()
        return webViewRuntime.loadEntryModule(workerScript.entrypoint)
    }
}
