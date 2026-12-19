package io.parity.truapi

import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerLaunch
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

internal class InstrumentedWorkerHost : WorkerEngine {
    private val started = CompletableFuture<WorkerAttempt>()
    val stopped = CompletableFuture<WorkerAttempt>()

    override fun start(attempt: WorkerAttempt): WorkerLaunch {
        started.complete(attempt)
        return object : WorkerLaunch {
            override fun stop() {
                stopped.complete(attempt)
            }
        }
    }

    fun awaitStart(): WorkerAttempt = started.get(10, TimeUnit.SECONDS)
}

/** A worker engine for a runtime whose test starts no worker. */
internal object NoWorkers : WorkerEngine, WorkerLaunch {
    override fun start(attempt: WorkerAttempt): WorkerLaunch = this

    override fun stop() = Unit
}
