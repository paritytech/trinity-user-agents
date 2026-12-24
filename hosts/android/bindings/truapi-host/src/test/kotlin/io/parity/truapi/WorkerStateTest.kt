package io.parity.truapi

import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.WorkerState

class WorkerStateTest {
    @Test
    fun `a collector sees every transition even if the worker has already stopped`() = runBlocking {
        val states = workerStates { observer ->
            observer.changed(WorkerState.Idle)
            observer.changed(WorkerState.Pending)
            observer.changed(WorkerState.Idle)
            observer.finished()
            null
        }

        assertEquals(listOf(WorkerState.Idle, WorkerState.Pending, WorkerState.Idle), states.toList())
    }
}
