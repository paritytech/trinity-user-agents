package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.logFailure
import kotlinx.coroutines.withContext
import timber.log.Timber
import uniffi.truapi.StackServices

/**
 * Reads the services [read] gives once per launch and keeps them, or the failure to read them, for the run: features
 * such as Coinage capture what they read when they start, and each runtime the app builds checks the copy it starts
 * from against the same read.
 *
 * [read] opens the core database, so the first read runs on the IO dispatcher, as does each chain config, which reads
 * the payment asset from the core database in [databaseDirectory].
 */
class StackServicesStore(
    private val read: () -> StackServices,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val databaseDirectory: () -> String,
) : StackServicesProvider {
    private val launched = lazy {
        runCatching { read() }
            .onFailure(::reportUnreadable)
            .logFailure("truapi: the app cannot read its services from the stack")
    }

    override suspend fun services(): Result<StackServices> =
        if (launched.isInitialized()) launched.value else withContext(coroutineDispatchers.io) { launched.value }

    override suspend fun chainConfig(config: String): String {
        val services = services().getOrNull() ?: return config
        return withContext(coroutineDispatchers.io) { services.chainConfig(config, databaseDirectory()) }
    }

    // Such a launch stops on the splash, so this line goes to Sentry under a `truapi.` tag. It names the error's type
    // and passes no throwable, since Timber would append its message and stack trace.
    private fun reportUnreadable(error: Throwable) {
        Timber.tag(UNREADABLE_TAG).e("%s: %s", UNREADABLE_MESSAGE, error.javaClass.name)
    }

    internal companion object {
        const val UNREADABLE_TAG = "truapi.stack"
        const val UNREADABLE_MESSAGE = "The app cannot read its services from the stack"
    }
}
