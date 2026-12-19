package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkObject
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.test_shared.assertFailure
import io.paritytech.polkadotapp.test_shared.assertFailureOf
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.tools_remoteconfig_api.FeatureFlag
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
import uniffi.truapi.NativeCoreDatabaseException
import uniffi.truapi.NativeFlagOverrideException
import java.io.File

class RealCoreFeatureFlagsTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    @Before
    fun buildWithTheDebugMenu() {
        mockkObject(FeatureFlags)
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns true
    }

    @After
    fun restoreBuildOptions() = unmockkObject(FeatureFlags)

    // The debug screen draws this list, so a change it misses leaves a switch showing a value no reader gets.
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `the list is sent again after each Firebase value and each override`() = runTest {
        val flags = coreFeatureFlagsUnder(tempFolder.root)
        val materialsStates = mutableListOf<FeatureFlag>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            flags.observeFlags().map { list -> list.single { flag -> flag.key == "materials_enabled" } }.toList(materialsStates)
        }
        runCurrent()

        flags.setRemoteValues(mapOf("materials_enabled" to true))
        runCurrent()
        flags.setOverride("materials_enabled", false).getOrThrow()
        runCurrent()

        assertEquals(
            listOf(
                FeatureFlag(key = "materials_enabled", remoteValue = null, override = null, value = false),
                FeatureFlag(key = "materials_enabled", remoteValue = true, override = null, value = true),
                FeatureFlag(key = "materials_enabled", remoteValue = true, override = false, value = false),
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

    // Readers name a flag by its Remote Config key. Remote Config also holds on/off values the core does not
    // declare, and a reader asking for one of those must get off, not a crash.
    @Test
    fun `a flag reads as the core decides it, and a key the core does not declare reads off`() = runTest {
        val flags = coreFeatureFlagsUnder(tempFolder.root)

        flags.setRemoteValues(mapOf("collectibles_enabled" to true, "not_a_core_flag" to true))

        assertEquals(
            mapOf("collectibles_enabled" to true, "materials_enabled" to false, "not_a_core_flag" to false),
            listOf("collectibles_enabled", "materials_enabled", "not_a_core_flag").associateWith(flags::isEnabled)
        )
    }

    // The override is the reason to open the debug menu: it has to hold while Firebase says otherwise, and after
    // the process is gone, in the database the next launch opens.
    @Test
    fun `an override outlives the process and beats the Firebase value`() = runTest {
        coreFeatureFlagsUnder(tempFolder.root).setOverride("materials_enabled", true).getOrThrow()

        val afterRestart = coreFeatureFlagsUnder(tempFolder.root)
        afterRestart.setRemoteValues(mapOf("materials_enabled" to false))

        assertEquals(
            FeatureFlag(key = "materials_enabled", remoteValue = false, override = true, value = true),
            afterRestart.materials()
        )
    }

    // A release build has no screen to undo an override with, so one left by an earlier debug-menu build of the
    // same app must not decide a flag there.
    @Test
    fun `a build without the debug menu ignores stored overrides and takes no new one`() = runTest {
        coreFeatureFlagsUnder(tempFolder.root).setOverride("materials_enabled", true).getOrThrow()
        every { FeatureFlags.isEnabled(FeatureOption.DEBUG_MENU) } returns false

        val withoutDebugMenu = coreFeatureFlagsUnder(tempFolder.root)
        val refused = withoutDebugMenu.setOverride("materials_enabled", true)

        assertFailureOf<NativeFlagOverrideException.Ignored>(refused)
        assertEquals(
            FeatureFlag(key = "materials_enabled", remoteValue = null, override = null, value = false),
            withoutDebugMenu.materials()
        )
    }

    @Test
    fun `an override for a key the core does not declare fails`() = runTest {
        assertFailure(coreFeatureFlagsUnder(tempFolder.root).setOverride("not_a_core_flag", true))
    }

    // The app has to start without the core database: every flag off, and the reason kept for whoever asks next.
    @Test
    fun `flags read off and say why when the core database cannot be opened`() = runTest {
        val flags = coreFeatureFlagsUnder(noBackupFilesDir = tempFolder.newFile())

        flags.setRemoteValues(mapOf("materials_enabled" to true))

        assertFailureOf<NativeCoreDatabaseException.Unavailable>(flags.store)
        assertEquals(
            Triple(false, emptyList<FeatureFlag>(), flags.store.exceptionOrNull()),
            Triple(
                flags.isEnabled("materials_enabled"),
                flags.observeFlags().first(),
                flags.setOverride("materials_enabled", true).exceptionOrNull(),
            )
        )
    }

    private suspend fun RealCoreFeatureFlags.materials() = observeFlags().first().single { flag -> flag.key == "materials_enabled" }
}

// The store opens in a directory under the no-backup one, so a regular file passed for it is a store that cannot open.
internal fun TestScope.coreFeatureFlagsUnder(noBackupFilesDir: File) = RealCoreFeatureFlags(
    context = mockk { every { this@mockk.noBackupFilesDir } returns noBackupFilesDir },
    dispatchers = testDispatchers(),
)
