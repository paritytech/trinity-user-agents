package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkObject
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState
import uniffi.truapi.NativeCoreDatabaseException
import uniffi.truapi.NativeFlagOverrideException
import uniffi.truapi.RemoteFlag
import java.io.File

class RealCoreFeatureFlagsTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    @Before
    fun spyOnBuildOptions() = mockkObject(FeatureFlags)

    @After
    fun restoreBuildOptions() = unmockkObject(FeatureFlags)

    // The debug screen draws this list, so a change it misses leaves a switch showing a value no reader gets.
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `the list is sent again after each Firebase value and each override`() = runTest {
        val flags = flagsOfABuild(debugMenu = true)
        val materialsStates = mutableListOf<CoreFlagState>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            flags.observeFlags().map { declared -> declared.getOrThrow().materials() }.toList(materialsStates)
        }
        runCurrent()

        flags.setRemoteValues(listOf(RemoteFlag("materials_enabled", true)))
        runCurrent()
        flags.setOverride(CoreFlag.MATERIALS_ENABLED, false).getOrThrow()
        runCurrent()

        assertEquals(
            listOf(
                CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = null, overrideEnabled = null, enabled = false),
                CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = true, overrideEnabled = null, enabled = true),
                CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = true, overrideEnabled = false, enabled = false),
            ),
            materialsStates
        )
    }

    // The first read in a process opens the database, which the screen collecting the list must not do on the main
    // thread.
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `the list is read on the io dispatcher, not where it is collected`() = runTest {
        val flags = coreFeatureFlagsUnder(tempFolder.root)

        val list = async(UnconfinedTestDispatcher(testScheduler)) { flags.observeFlags().first() }
        val readWhereCollected = list.isCompleted
        runCurrent()

        assertEquals(false to true, readWhereCollected to list.isCompleted)
    }

    // Remote Config also holds on/off values the core does not declare, and forwarding one with the rest must not
    // keep the declared flags from their values.
    @Test
    fun `a flag reads as the core decides it from the forwarded values`() = runTest {
        val flags = coreFeatureFlagsUnder(tempFolder.root)

        flags.setRemoteValues(listOf(RemoteFlag("collectibles_enabled", true), RemoteFlag("not_a_core_flag", true)))

        assertEquals(
            mapOf(CoreFlag.COLLECTIBLES_ENABLED to true, CoreFlag.MATERIALS_ENABLED to false),
            listOf(CoreFlag.COLLECTIBLES_ENABLED, CoreFlag.MATERIALS_ENABLED).associateWith(flags::isEnabled)
        )
    }

    // The override is the reason to open the debug menu: it has to hold while Firebase says otherwise, and after
    // the process is gone, in the database the next launch opens.
    @Test
    fun `an override outlives the process and beats the Firebase value`() = runTest {
        flagsOfABuild(debugMenu = true).setOverride(CoreFlag.MATERIALS_ENABLED, true).getOrThrow()

        val afterRestart = flagsOfABuild(debugMenu = true)
        afterRestart.setRemoteValues(listOf(RemoteFlag("materials_enabled", false)))

        assertEquals(
            CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = false, overrideEnabled = true, enabled = true),
            afterRestart.observeFlags().first().getOrThrow().materials()
        )
    }

    // A release build has no screen to undo an override with, so one left by an earlier debug-menu build of the
    // same app must not decide a flag there.
    @Test
    fun `a build without the debug menu ignores stored overrides and takes no new one`() = runTest {
        flagsOfABuild(debugMenu = true).setOverride(CoreFlag.MATERIALS_ENABLED, true).getOrThrow()

        val withoutDebugMenu = flagsOfABuild(debugMenu = false)
        val refused = withoutDebugMenu.setOverride(CoreFlag.MATERIALS_ENABLED, true)

        assertFailureOf<NativeFlagOverrideException.Ignored>(refused)
        assertEquals(
            CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = null, overrideEnabled = null, enabled = false),
            withoutDebugMenu.observeFlags().first().getOrThrow().materials()
        )
    }

    // The app has to start without the core database: every flag off, and the reason kept for whoever asks next.
    @Test
    fun `flags read off and say why when the core database cannot be opened`() = runTest {
        val flags = coreFeatureFlagsUnder(noBackupFilesDir = tempFolder.newFile())

        flags.setRemoteValues(listOf(RemoteFlag("materials_enabled", true)))

        assertFailureOf<NativeCoreDatabaseException.Unavailable>(flags.store)
        assertEquals(
            Triple(false, flags.store.exceptionOrNull(), flags.store.exceptionOrNull()),
            Triple(
                flags.isEnabled(CoreFlag.MATERIALS_ENABLED),
                flags.observeFlags().first().exceptionOrNull(),
                flags.setOverride(CoreFlag.MATERIALS_ENABLED, true).exceptionOrNull(),
            )
        )
    }

    private fun TestScope.flagsOfABuild(debugMenu: Boolean): RealCoreFeatureFlags {
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns debugMenu
        return coreFeatureFlagsUnder(tempFolder.root)
    }

    private fun List<CoreFlagState>.materials() = single { state -> state.flag == CoreFlag.MATERIALS_ENABLED }
}

// The store opens in a directory under the no-backup one, so a regular file passed for it is a store that cannot open.
internal fun TestScope.coreFeatureFlagsUnder(noBackupFilesDir: File) = RealCoreFeatureFlags(
    context = mockk { every { this@mockk.noBackupFilesDir } returns noBackupFilesDir },
    dispatchers = testDispatchers(),
)
