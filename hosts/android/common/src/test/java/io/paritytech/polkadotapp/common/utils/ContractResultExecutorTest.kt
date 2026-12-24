package io.paritytech.polkadotapp.common.utils

import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.contract.ActivityResultContract
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.paritytech.polkadotapp.common.domain.errors.UserCancellation
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ContractResultExecutorTest {
    private val launcher = mockk<ActivityResultLauncher<String>>(relaxed = true)
    private val callback = slot<ActivityResultCallback<String>>()
    private val registry = mockk<ActivityResultRegistry> {
        every { register(any(), any<ActivityResultContract<String, String>>(), capture(callback)) } returns launcher
    }
    private val lifecycleObserver = slot<LifecycleEventObserver>()
    private val activityLifecycle = mockk<Lifecycle>(relaxed = true) {
        every { addObserver(capture(lifecycleObserver)) } returns Unit
    }
    private val activity = mockk<ComponentActivity> {
        every { activityResultRegistry } returns registry
        every { lifecycle } returns activityLifecycle
        every { runOnUiThread(any()) } answers { firstArg<Runnable>().run() }
    }
    private val contextManager = mockk<ContextManager> {
        every { getActivity() } returns activity
    }
    private val coroutineDispatchers = mockk<CoroutineDispatchers> {
        every { main } returns Dispatchers.Unconfined
    }
    private val handledOutputs = mutableListOf<String>()
    private val executor = RecordingExecutor()

    @Test
    fun `resumes with the handled output and unregisters the launcher once`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }

        callback.captured.onActivityResult("output")

        assertEquals(Result.success("handled output"), execution.await())
        verify(exactly = 1) { launcher.unregister() }
    }

    @Test
    fun `unregisters the launcher when the wait is cancelled before a result`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }

        execution.cancel()

        verify(exactly = 1) { launcher.unregister() }
    }

    @Test
    fun `ignores a result that arrives after cancellation`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }
        execution.cancel()

        callback.captured.onActivityResult("late output")

        assertEquals(emptyList<String>(), handledOutputs)
        verify(exactly = 1) { launcher.unregister() }
    }

    @Test
    fun `fails with a lost result and unregisters once when the activity is destroyed`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }

        destroyActivity()

        val error = execution.await().exceptionOrNull()
        assertTrue("Expected ActivityResultLostException, got $error", error is ActivityResultLostException)
        verifyReleasedOnce()
    }

    @Test
    fun `a result lost to a destroyed activity is a user cancellation`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }

        destroyActivity()

        val error = execution.await().exceptionOrNull()
        assertTrue("Expected a UserCancellation, got $error", error is UserCancellation)
    }

    @Test
    fun `fails without launching when no activity is attached`() = runTest {
        every { contextManager.getActivity() } returns null

        val error = executor.execute().exceptionOrNull()

        assertTrue("Expected NoAttachedActivityException, got $error", error is NoAttachedActivityException)
        verify(exactly = 0) { launcher.launch(any()) }
    }

    @Test
    fun `stops watching the activity once the result arrives`() = runTest {
        val execution = async(start = CoroutineStart.UNDISPATCHED) { executor.execute() }

        callback.captured.onActivityResult("output")
        execution.await()

        verifyReleasedOnce()
    }

    private fun destroyActivity() {
        lifecycleObserver.captured.onStateChanged(activity, Lifecycle.Event.ON_DESTROY)
    }

    private fun verifyReleasedOnce() {
        verify(exactly = 1) { launcher.unregister() }
        verify(exactly = 1) { activityLifecycle.removeObserver(lifecycleObserver.captured) }
    }

    private inner class RecordingExecutor : ContractResultExecutor<String, String, String>(
        contextManager,
        coroutineDispatchers,
        mockk(),
    ) {
        override fun createInput(): String = "input"

        override fun handleResult(result: String): Result<String> {
            handledOutputs += result
            return Result.success("handled $result")
        }
    }
}
