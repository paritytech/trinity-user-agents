package io.paritytech.polkadotapp.feature_dotns_impl.presentation

import android.util.Log
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import timber.log.Timber

@OptIn(ExperimentalCoroutinesApi::class)
class SavedDotNsTldCleanupTest {
    private val io = StandardTestDispatcher()
    private val preferences = mockk<Preferences>(relaxed = true)
    private val reports = mutableListOf<String>()
    private val reportTree = object : Timber.Tree() {
        override fun log(priority: Int, tag: String?, message: String, t: Throwable?) {
            if (priority == Log.WARN && tag == "truapi.stack") reports += message
        }
    }

    @Before
    fun plantReportTree() = Timber.plant(reportTree)

    @After
    fun uprootReportTree() = Timber.uproot(reportTree)

    // An install whose saved TLD differs had its accounts derived under another TLD, which only this report reveals.
    @Test
    fun `a saved TLD that differs from the stack's is reported and removed`() {
        clean(saved = "dot", stack = "paseo")

        assertEquals(listOf("The saved dotNS TLD dot differs from the stack's TLD paseo"), reports)
        verify { preferences.removeField(SavedDotNsTldCleanup.KEY) }
    }

    @Test
    fun `a saved TLD that matches the stack's is removed without a report`() {
        clean(saved = "paseo", stack = "paseo")

        assertEquals(emptyList<String>(), reports)
        verify { preferences.removeField(SavedDotNsTldCleanup.KEY) }
    }

    // The app starts its initializers on the main thread, and a start that waits on the preferences file is an ANR.
    @Test
    fun `the cleanup touches the preferences only on the IO dispatcher`() {
        start(saved = "dot", stack = "paseo")

        verify(exactly = 0) { preferences.getString(any()) }
        io.scheduler.advanceUntilIdle()
        verify { preferences.removeField(SavedDotNsTldCleanup.KEY) }
    }

    // Without the stack's TLD there is nothing to compare with, so the saved one waits for a build whose stack opens.
    @Test
    fun `the saved TLD stays while the bundled stack cannot be opened`() {
        clean(saved = "dot", stack = null)

        verify(exactly = 0) { preferences.removeField(any()) }
    }

    private fun clean(saved: String, stack: String?) {
        start(saved, stack)
        io.scheduler.advanceUntilIdle()
    }

    // An unconfined scope runs a launch in place, as the main thread's immediate dispatcher that starts the app does.
    private fun start(saved: String, stack: String?) {
        every { preferences.getString(SavedDotNsTldCleanup.KEY) } returns saved
        val tldProvider = mockk<DotNsTldProvider> {
            every { currentTldOrNull() } returns stack?.let { DotNsTld.parse(it) }
        }

        with(ComputationalScope(CoroutineScope(Dispatchers.Unconfined))) {
            SavedDotNsTldCleanup(preferences, tldProvider, TestCoroutineDispatchers(io)).initialize().getOrThrow()
        }
    }
}
