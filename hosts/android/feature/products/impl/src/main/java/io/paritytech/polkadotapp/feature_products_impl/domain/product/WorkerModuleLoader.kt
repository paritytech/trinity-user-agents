package io.paritytech.polkadotapp.feature_products_impl.domain.product

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.await
import io.paritytech.polkadotapp.common.utils.readNBytesCompat
import io.paritytech.polkadotapp.feature_products_api.model.ProductExecutable
import kotlinx.coroutines.withContext
import okhttp3.CacheControl
import okhttp3.Call
import okhttp3.Request
import uniffi.truapi.ProductId
import java.io.InputStream
import java.net.URI
import javax.inject.Inject

private const val MAX_MODULE_BYTES = 16 * 1024 * 1024

class WorkerModuleLoader @Inject constructor(
    private val archive: ProductWorkerArchive,
    private val calls: Call.Factory,
    private val dispatchers: CoroutineDispatchers,
) {
    suspend fun load(productId: ProductId, script: ProductExecutable.Worker): ByteArray = withContext(dispatchers.io) {
        val url = URI(script.scriptUrl)
        if (script.isDevelopment) {
            require(url.scheme == "http" || url.scheme == "https") { "Expected an HTTP(S) worker URL" }
            val request = Request.Builder().url(script.scriptUrl).cacheControl(CacheControl.FORCE_NETWORK).build()
            calls.newCall(request).await().use { response ->
                require(response.isSuccessful) { "Worker request failed with HTTP ${response.code}" }
                requireNotNull(response.body).byteStream().readModule()
            }
        } else {
            val path = url.path.removePrefix("/")
            archive.file(productId, path).getOrThrow().inputStream().use { it.readModule() }
        }
    }

    private fun InputStream.readModule(): ByteArray {
        val bytes = readNBytesCompat(MAX_MODULE_BYTES + 1)
        require(bytes.size <= MAX_MODULE_BYTES) { "Worker module exceeds $MAX_MODULE_BYTES bytes" }
        return bytes
    }
}
