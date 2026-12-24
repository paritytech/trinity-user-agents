package io.paritytech.polkadotapp.common.presentation.navigation

import androidx.arch.core.executor.ArchTaskExecutor
import androidx.arch.core.executor.TaskExecutor
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.SavedStateHandle
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import io.mockk.every
import io.mockk.mockk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Test

private const val RESULT_KEY = "result"

class NavigationResultsTest {
    private val observingEntry = backStackEntry()
    private val previousEntry = backStackEntry()
    private val navController = mockk<NavController>()
    private val lifecycleOwner = ResumedLifecycleOwner()
    private val receivedResults = mutableListOf<String>()

    @Before
    fun setUp() {
        ArchTaskExecutor.getInstance().setDelegate(CallerThreadTaskExecutor())
        every { navController.currentBackStackEntry } returns observingEntry
    }

    @After
    fun tearDown() {
        ArchTaskExecutor.getInstance().setDelegate(null)
    }

    @Test
    fun `delivers the result and clears it from the observing entry`() {
        observingEntry.savedStateHandle[RESULT_KEY] = "created"

        navController.observeNavigationResult(RESULT_KEY, lifecycleOwner, receivedResults::add)

        assertEquals(listOf("created"), receivedResults)
        assertFalse(observingEntry.savedStateHandle.contains(RESULT_KEY))
    }

    @Test
    fun `keeps the result that the callback forwards to the previous entry`() {
        observingEntry.savedStateHandle[RESULT_KEY] = "created"

        navController.observeNavigationResult<String>(RESULT_KEY, lifecycleOwner) { result ->
            withPreviousEntryCurrent()
            previousEntry.savedStateHandle[RESULT_KEY] = result
        }

        assertEquals("created", previousEntry.savedStateHandle.get<String>(RESULT_KEY))
    }

    private fun withPreviousEntryCurrent() {
        every { navController.currentBackStackEntry } returns previousEntry
    }

    private fun backStackEntry(): NavBackStackEntry {
        val savedStateHandle = SavedStateHandle()
        return mockk { every { this@mockk.savedStateHandle } returns savedStateHandle }
    }
}

private class ResumedLifecycleOwner : LifecycleOwner {
    override val lifecycle: LifecycleRegistry = LifecycleRegistry.createUnsafe(this)

    init {
        lifecycle.currentState = Lifecycle.State.RESUMED
    }
}

private class CallerThreadTaskExecutor : TaskExecutor() {
    override fun executeOnDiskIO(runnable: Runnable) = runnable.run()

    override fun postToMainThread(runnable: Runnable) = runnable.run()

    override fun isMainThread(): Boolean = true
}
