package io.parity.truapi

import uniffi.truapi.WorkerEngine
import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.ProductId
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

internal class InstrumentedWorkerHost : WorkerEngine {
    data class Start(val attempt: WorkerAttempt, val host: NativeTrUApiHostRuntime)

    private val started = CompletableFuture<Start>()
    val stopped = CompletableFuture<ULong>()

    override fun start(productId: ProductId, attempt: WorkerAttempt, host: NativeTrUApiHostRuntime) {
        started.complete(Start(attempt, host))
    }

    override fun stop(productId: ProductId, attemptId: ULong) {
        stopped.complete(attemptId)
    }

    fun awaitStart(): Start = started.get(10, TimeUnit.SECONDS)
}

/** A worker engine for a runtime whose test starts no worker. */
internal object NoWorkers : WorkerEngine {
    override fun start(productId: ProductId, attempt: WorkerAttempt, host: NativeTrUApiHostRuntime) = Unit

    override fun stop(productId: ProductId, attemptId: ULong) = Unit
}
