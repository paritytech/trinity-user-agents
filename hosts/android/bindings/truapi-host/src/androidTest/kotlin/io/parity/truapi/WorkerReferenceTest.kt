package io.parity.truapi

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.CoreRemoteConfigOverrides
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.NoHandle
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerState
import uniffi.truapi.ProductId
import uniffi.truapi.ProductRendererRenderRequest
import uniffi.truapi.RenderContext
import uniffi.truapi.RendererNode
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class WorkerReferenceTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val directory = context.noBackupFilesDir.resolve("worker-${UUID.randomUUID()}")

    @After
    fun cleanUp() {
        directory.deleteRecursively()
    }

    @Test
    fun afterCloseStateCollectionCompletesAndWorkerCommandsAreRejected() = runBlocking {
        directory.mkdirs()
        val remoteConfig = CoreRemoteConfigStore.open(directory.absolutePath, CoreRemoteConfigOverrides.IGNORED)
        val runtime = TrUAPIHostRuntime(InertHostBridge(context), instrumentedRuntimeConfig(), remoteConfig, NoWorkers)
        val product = ProductId.parse("worker.testnet").getOrThrow()
        val states = runtime.workerExecutionState(product)
        val card = RenderContext.PocketCard("loyalty")
        val action = HostRendererActionSubscribeItem(card, "press", byteArrayOf())
        runtime.close()

        assertNull(withTimeout(10_000) { states.firstOrNull() })
        assertClosed { runtime.claimWorker(product) }
        assertClosed { runtime.reloadWorker(product) }
        assertClosed { runtime.publishWorkerRendererAction(product, action) }
        assertClosed { runtime.resolveWorkerMaterials(WorkerExecution(NoHandle), RendererNode.Nil, card, false) }
    }

    @Test
    fun aWorkerCommandDuringStopIsRejectedWithoutWaitingForClose() {
        directory.mkdirs()
        val workers = InstrumentedWorkerHost()
        val product = ProductId.parse("worker.testnet").getOrThrow()
        val remoteConfig = CoreRemoteConfigStore.open(directory.absolutePath, CoreRemoteConfigOverrides.IGNORED)
        TrUAPIHostRuntime(InertHostBridge(context), instrumentedRuntimeConfig(), remoteConfig, workers).use { runtime ->
            requireNotNull(runtime.claimWorker(product)).use {
                val checked = workers.stopped.thenRun {
                    CompletableFuture.runAsync { assertClosed { runtime.reloadWorker(product) } }.get(5, TimeUnit.SECONDS)
                }
                runtime.close()
                checked.get(5, TimeUnit.SECONDS)
            }
        }
    }

    private fun assertClosed(call: () -> Unit) {
        val failure = assertThrows(IllegalStateException::class.java) { call() }
        assertEquals("TrUAPIHostRuntime is closed", failure.message)
    }

    @Test
    fun aPendingWaitEndsWhenItsClaimOrSessionEnds() = runBlocking {
        directory.mkdirs()
        val bridge = InertHostBridge(context)
        val workers = InstrumentedWorkerHost()
        val remoteConfig = CoreRemoteConfigStore.open(directory.absolutePath, CoreRemoteConfigOverrides.IGNORED)
        TrUAPIHostRuntime(bridge, instrumentedRuntimeConfig(), remoteConfig, workers).use { runtime ->
            assertNull(runtime.claimWorker(ProductId.parse("worker.dot").getOrThrow()))
            val product = ProductId.parse("worker.testnet").getOrThrow()
            val chat = requireNotNull(runtime.claimWorker(product))
            val pocket = requireNotNull(runtime.claimWorker(product))
            withTimeout(10_000) {
                val chatWait = async(start = CoroutineStart.UNDISPATCHED) { chat.waitForExecution() }
                val pocketWait = async(start = CoroutineStart.UNDISPATCHED) { pocket.waitForExecution() }
                yield()
                pocket.release()
                assertNull(pocketWait.await())
                assertNull(pocket.waitForExecution())
                assertFalse(chatWait.isCompleted)
                runtime.close()
                assertNull(chatWait.await())
            }
            chat.release()
        }
    }

    @Test
    fun chatAndPocketOwnTheWorkerWhileARenderCanStillBeOpenAtLastRelease() = runBlocking {
        directory.mkdirs()
        val product = ProductId.parse("worker.testnet").getOrThrow()
        val bridge = InertHostBridge(context)
        val workers = InstrumentedWorkerHost()
        val remoteConfig = CoreRemoteConfigStore.open(directory.absolutePath, CoreRemoteConfigOverrides.IGNORED)
        TrUAPIHostRuntime(bridge, instrumentedRuntimeConfig(), remoteConfig, workers).use { runtime ->
            val chat = requireNotNull(runtime.claimWorker(product))
            val pocket = requireNotNull(runtime.claimWorker(product))
            val attempt = workers.awaitStart()
            attempt.openExecution(bridge).use { execution ->
                val endpoint = execution.startWsBridge()
                val opened = CompletableDeferred<Unit>()
                val received = Channel<ByteString>(Channel.UNLIMITED)
                val client = OkHttpClient()
                val request = Request.Builder().url("ws://127.0.0.1:${endpoint.port}/?t=${endpoint.token}").build()
                val socket = client.newWebSocket(request, object : WebSocketListener() {
                    override fun onOpen(webSocket: WebSocket, response: Response) {
                        opened.complete(Unit)
                    }

                    override fun onMessage(webSocket: WebSocket, bytes: ByteString) {
                        received.trySend(bytes)
                    }

                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                        received.close(t)
                    }
                })
                try {
                    withTimeout(10_000) {
                        opened.await()
                        assertTrue(attempt.moduleStarted())
                        assertEquals(WorkerState.Pending, runtime.workerExecutionState(product).first())
                        suspend fun handshake(codecVersion: Byte) {
                            // SCALE request id "p", system.handshake, request envelope and codec version.
                            assertTrue(socket.send(byteArrayOf(4, 112, 1, 0, 0, 0, codecVersion).toByteString()))
                            received.receive()
                        }
                        handshake(2)
                        assertEquals(WorkerState.Pending, runtime.workerExecutionState(product).first())
                        handshake(3)
                        val ready = requireNotNull(pocket.waitForExecution())
                        val face = ready.render(ProductRendererRenderRequest(RenderContext.PocketCard("loyalty"), byteArrayOf()))
                        val first = launch { face.collect {} }
                        received.receive()
                        first.cancelAndJoin()
                        received.receive()
                        val render = async { runCatching { face.collect {} } }
                        received.receive()
                        pocket.release()
                        pocket.release()
                        assertFalse(workers.stopped.isDone)
                        chat.release()
                        assertEquals(attempt, workers.stopped.get(10, TimeUnit.SECONDS))
                        assertTrue(render.await().exceptionOrNull() is RendererStreamException)
                    }
                } finally {
                    socket.cancel()
                    client.dispatcher.executorService.shutdown()
                }
            }
        }
    }
}
