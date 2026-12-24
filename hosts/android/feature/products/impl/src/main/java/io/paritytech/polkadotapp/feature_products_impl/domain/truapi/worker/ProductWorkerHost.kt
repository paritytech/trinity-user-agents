package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatSurfaces
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductScriptResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductWorkerArchive
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductChatHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductTrUAPIHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIChainDirectory
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ChatWorkerNavigation
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import uniffi.truapi.HostRejection
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEnvironment
import uniffi.truapi.WorkerHost
import uniffi.truapi.WorkerLaunch
import uniffi.truapi.WorkerSource
import java.net.URI
import javax.inject.Inject

class ProductWorkerHost @Inject constructor(
    private val hostBridgeFactory: ProductTrUAPIHostBridge.Factory,
    private val chainDirectory: TrUAPIChainDirectory,
    private val scriptResolver: ProductScriptResolver,
    private val archive: ProductWorkerArchive,
    private val chatSurfaces: ProductChatSurfaces,
    private val navigation: ChatWorkerNavigation,
    private val dispatchers: CoroutineDispatchers,
) : WorkerHost {
    override suspend fun prepare(attempt: WorkerAttempt): WorkerEnvironment {
        val scope = CoroutineScope(SupervisorJob() + dispatchers.main)
        try {
            val productId = attempt.productId()
            val script = scriptResolver.resolveWorker(productId).getOrThrow()
            val source = if (script.isDevelopment) {
                WorkerSource.Development(script.scriptUrl)
            } else {
                val root = archive.root(productId).getOrThrow()
                WorkerSource.Archive(root.absolutePath, URI(script.scriptUrl).path.removePrefix("/"))
            }
            val chat = if (script.includesChat) ProductChatHostBridge(productId, chatSurfaces[productId]) else null
            val chains = chainDirectory.resolve()
            currentCoroutineContext().ensureActive()
            val execution = hostBridgeFactory.create(scope).attachWorker(
                attempt,
                productId,
                chains,
                navigation.policy(productId, scope),
                chat,
            ).getOrThrow()
            return execution.workerEnvironment(source, object : WorkerLaunch {
                override fun stop() = scope.cancel()
            })
        } catch (failure: Throwable) {
            scope.cancel()
            if (failure is HostRejection || failure is CancellationException) throw failure
            throw HostRejection.Rejected(failure.message ?: failure.toString())
        }
    }
}
