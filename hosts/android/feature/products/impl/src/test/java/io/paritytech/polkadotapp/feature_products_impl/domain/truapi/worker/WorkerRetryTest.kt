package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WorkerRetryTest {
    @Test
    fun `a stream reopened as many times as allowed then throws its last failure`() = runTest {
        var opened = 0
        val failing = flow<String> {
            opened++
            throw IllegalStateException("renderer gone")
        }

        val result = runCatching { failing.reopenAfterFailure("face") { failures -> failures < 2 }.toList() }

        assertTrue(result.exceptionOrNull() is IllegalStateException)
        assertEquals(3, opened)
    }
}
