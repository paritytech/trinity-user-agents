package io.paritytech.polkadotapp.app

import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEngine
import uniffi.truapi.ProductId

/** A worker engine for a runtime whose test starts no worker. */
internal object NoWorkers : WorkerEngine {
    override fun start(productId: ProductId, attempt: WorkerAttempt, host: NativeTrUApiHostRuntime) = Unit

    override fun stop(productId: ProductId, attemptId: ULong) = Unit
}
