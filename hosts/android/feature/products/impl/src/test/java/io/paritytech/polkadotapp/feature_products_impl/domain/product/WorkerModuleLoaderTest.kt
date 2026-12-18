package io.paritytech.polkadotapp.feature_products_impl.domain.product

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_products_api.model.ProductExecutable
import io.paritytech.polkadotapp.feature_products_api.model.SemVer
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.ProductId
import java.io.File
import java.io.RandomAccessFile

class WorkerModuleLoaderTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val productId = ProductId.parse("echo.dot").getOrThrow()
    private val script = ProductExecutable.Worker(
        scriptUrl = "https://worker.echo.dot/entry%20point.js?v=1",
        appVersion = SemVer.ZERO,
        includesChat = true,
        includesPocket = false,
        pocketCards = emptyList(),
    )
    private val calls = mockk<Call.Factory>()
    private val source = "globalThis.truapi".encodeToByteArray()

    @Test
    fun `a published worker loads the entry from its own archive`() = runTest {
        val archive = temp.newFolder()
        File(archive, "entry point.js").writeBytes(source)

        assertArrayEquals(source, loader(archive).load(productId, script))
    }

    @Test
    fun `a published path cannot escape its archive or retry over HTTP`() = runTest {
        val archive = temp.newFolder()
        temp.newFile("outside.js").writeBytes(source)
        val invalid = script.copy(scriptUrl = "https://worker.echo.dot/%2e%2e/outside.js")

        val result = runCatching { loader(archive).load(productId, invalid) }

        assertTrue(result.exceptionOrNull() is IllegalArgumentException)
        verify(exactly = 0) { calls.newCall(any()) }
    }

    @Test
    fun `a worker larger than 16 MiB is refused before it enters the interpreter`() = runTest {
        val archive = temp.newFolder()
        RandomAccessFile(File(archive, "entry point.js"), "rw").use { it.setLength(16L * 1024 * 1024 + 1) }

        val result = runCatching { loader(archive).load(productId, script) }

        assertTrue(result.exceptionOrNull() is IllegalArgumentException)
    }

    @Test
    fun `a development worker fetches the latest script from the configured server`() = runTest {
        val dev = script.copy(scriptUrl = "http://127.0.0.1:8080/worker.js", isDevelopment = true)
        every { calls.newCall(any()) } answers {
            val request = firstArg<Request>()
            val response = Response.Builder()
                .request(request)
                .protocol(Protocol.HTTP_1_1)
                .code(200)
                .message("OK")
                .body(source.toResponseBody())
                .build()
            val call = mockk<Call>()
            every { call.enqueue(any()) } answers { firstArg<Callback>().onResponse(call, response) }
            call
        }

        assertArrayEquals(source, loader(temp.root).load(productId, dev))
        verify { calls.newCall(match { it.url.toString() == dev.scriptUrl && it.cacheControl.noCache }) }
    }

    private fun TestScope.loader(archive: File): WorkerModuleLoader {
        val resolver = mockk<DotNsResolver> {
            coEvery { resolveToLocalUri("worker.echo.dot") } returns Result.success(mockk { every { path } returns archive.path })
        }
        return WorkerModuleLoader(ProductWorkerArchive(resolver), calls, testDispatchers())
    }
}
