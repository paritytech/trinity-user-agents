package io.paritytech.polkadotapp.app

import uniffi.truapi.WorkerAttempt
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerLaunch

/** A worker engine for a runtime whose test starts no worker. */
internal object NoWorkers : WorkerEngine, WorkerLaunch {
    override fun start(attempt: WorkerAttempt): WorkerLaunch = this

    override fun stop() = Unit
}
