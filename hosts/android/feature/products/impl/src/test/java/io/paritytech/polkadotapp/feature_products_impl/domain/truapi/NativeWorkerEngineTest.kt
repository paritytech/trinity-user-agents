package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.parity.truapi.HostBridge
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.openExecution
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.BundledStack
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.Stack
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerHost
import uniffi.truapi.WorkerLaunch
import uniffi.truapi.WorkerSource
import uniffi.truapi.nativeWorkerEngine
import java.io.File

class NativeWorkerEngineTest {
    @get:Rule
    val temp = TemporaryFolder()

    @Test
    fun `a native engine passed through Kotlin can start a worker and release its host services`() = runBlocking {
        val assets = File(System.getProperty("truapi.stackAssets"), "stacks")
        val stack = BundledStack(File(assets, "stack.build.json").readBytes(), File(assets, "stack.json").readBytes())
        val product = Stack.openBundled(stack).use { it.personhoodProductId() }
        val config = HostRuntimeConfig(hostName = "Test", stack = stack, databaseDirectory = temp.newFolder().absolutePath)
        val bridge = mockk<HostBridge>(relaxed = true)
        val stopped = CompletableDeferred<Unit>()
        val entry = temp.newFile("worker.js").apply { writeText("if (!globalThis.truapi) throw Error('missing SDK')") }
        val host = mockk<WorkerHost>()
        coEvery { host.prepare(any()) } answers {
            val execution = firstArg<WorkerAttempt>().openExecution(bridge)
            execution.workerEnvironment(WorkerSource.Archive(temp.root.absolutePath, entry.name), object : WorkerLaunch {
                override fun stop() {
                    execution.close()
                    stopped.complete(Unit)
                }
            })
        }

        withTimeout(20_000) {
            TrUAPIHostRuntime(bridge, config, nativeWorkerEngine(host)).use { runtime ->
                requireNotNull(runtime.claimWorker(product)).use { claim ->
                    assertNotNull(claim.waitForExecution())
                    assertFalse(stopped.isCompleted)
                }
                stopped.await()
            }
        }
    }
}
