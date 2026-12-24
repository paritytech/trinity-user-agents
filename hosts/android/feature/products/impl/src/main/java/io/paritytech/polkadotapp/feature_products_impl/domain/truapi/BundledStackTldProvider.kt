package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import kotlinx.coroutines.withContext
import uniffi.truapi.Stack
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Serves the TLD of [stack], the Trinity stack the build bundles, or none when it could not be opened. The stack
 * gives it as its network suffix, the TLD's bytes.
 *
 * Opening the stack loads the core, so it waits for the first read, and [getTld] opens it on the IO dispatcher: the
 * app builds this provider on the main thread at start, and its initializers read the TLD from coroutines on the
 * main thread.
 */
@Singleton
class BundledStackTldProvider @Inject constructor(
    stack: Lazy<Stack?>,
    private val coroutineDispatchers: CoroutineDispatchers,
) : DotNsTldProvider {
    private val tld = lazy { stack.get()?.let { DotNsTld.parse(it.networkSuffix().decodeToString()) } }

    override fun currentTldOrNull(): DotNsTld? = tld.value

    override suspend fun getTld(): Result<DotNsTld> {
        val opened = if (tld.isInitialized()) tld.value else withContext(coroutineDispatchers.io) { tld.value }
        return opened?.let { Result.success(it) }
            ?: Result.failure(IllegalStateException("the bundled Trinity stack could not be opened"))
    }
}
