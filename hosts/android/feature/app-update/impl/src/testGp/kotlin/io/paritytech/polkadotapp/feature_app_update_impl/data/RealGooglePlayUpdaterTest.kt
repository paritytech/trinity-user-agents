package io.paritytech.polkadotapp.feature_app_update_impl.data

import android.app.Activity
import android.content.Context
import com.google.android.gms.tasks.OnCanceledListener
import com.google.android.gms.tasks.OnCompleteListener
import com.google.android.gms.tasks.Task
import com.google.android.play.core.appupdate.AppUpdateInfo
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateOptions
import com.google.android.play.core.install.model.AppUpdateType
import com.google.android.play.core.install.model.InstallStatus
import com.google.android.play.core.install.model.UpdateAvailability
import io.mockk.every
import io.mockk.mockk
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

@Suppress("DEPRECATION")
class RealGooglePlayUpdaterTest {
    private val activity = mockk<Activity>()
    private val startedFlows = mutableListOf<Int>()
    private var installedUpdates = 0

    private val appUpdateManager = mockk<AppUpdateManager> {
        every { startUpdateFlow(any(), any(), any()) } answers {
            startedFlows += thirdArg<AppUpdateOptions>().appUpdateType()
            mockk(relaxed = true)
        }
        every { completeUpdate() } answers {
            installedUpdates++
            mockk(relaxed = true)
        }
    }
    private val context = mockk<Context> {
        every { packageName } returns APP
        every { packageManager.getInstallerPackageName(APP) } returns GOOGLE_PLAY_STORE
    }
    private val updater = RealGooglePlayUpdater(context, appUpdateManager)

    @Test
    fun `only an install made by the Play Store can update through Google Play`() {
        val installers = listOf(GOOGLE_PLAY_STORE, "dev.firebase.appdistribution", "com.android.shell", null)

        val installedByGooglePlay = installers.map { installer ->
            every { context.packageManager.getInstallerPackageName(APP) } returns installer
            RealGooglePlayUpdater(context, appUpdateManager).installedThisApp
        }

        assertEquals(listOf(true, false, false, false), installedByGooglePlay)
    }

    @Test
    fun `a required update opens the screen that covers the app`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        val shown = updater.showRequiredUpdate(activity)

        assertEquals(true to listOf(AppUpdateType.IMMEDIATE), shown to startedFlows)
    }

    @Test
    fun `a recommended update opens the dialog that leaves the app usable`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        val downloaded = updater.offerRecommendedUpdate(activity)

        assertEquals(false to listOf(AppUpdateType.FLEXIBLE), downloaded to startedFlows)
    }

    // A user who skipped the update would otherwise be asked again every time they come back to the app.
    @Test
    fun `a recommended update is offered once per launch`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        updater.offerRecommendedUpdate(activity)
        updater.offerRecommendedUpdate(activity)

        assertEquals(listOf(AppUpdateType.FLEXIBLE), startedFlows)
    }

    @Test
    fun `a recommended update is offered once it reaches this user`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_NOT_AVAILABLE)
        updater.offerRecommendedUpdate(activity)
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        updater.offerRecommendedUpdate(activity)

        assertEquals(listOf(AppUpdateType.FLEXIBLE), startedFlows)
    }

    @Test
    fun `a recommended update that is still downloading is not asked for again`() = runTest {
        googlePlayReports(UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS, installStatus = InstallStatus.DOWNLOADING)

        val downloaded = updater.offerRecommendedUpdate(activity)

        assertEquals(false to emptyList<Int>(), downloaded to startedFlows)
    }

    // Installing restarts the app, so the user picks the moment and does not lose what they were doing.
    @Test
    fun `a downloaded update waits for the user to install it`() = runTest {
        googlePlayReports(UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS, installStatus = InstallStatus.DOWNLOADED)

        val downloaded = updater.offerRecommendedUpdate(activity)
        val installedBeforeAsked = installedUpdates
        updater.installDownloadedUpdate()

        assertEquals(Triple(true, 0, 1), Triple(downloaded, installedBeforeAsked, installedUpdates))
    }

    // A staged rollout, or a build number published ahead of the release, leaves Google Play with nothing to install.
    @Test
    fun `nothing is shown while Google Play has no update for this user`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_NOT_AVAILABLE)

        val shown = listOf(updater.showRequiredUpdate(activity), updater.offerRecommendedUpdate(activity))

        assertEquals(listOf(false, false) to emptyList<Int>(), shown to startedFlows)
    }

    @Test
    fun `nothing is shown when Google Play does not allow the flow`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE, allowedTypes = emptySet())

        val shown = listOf(updater.showRequiredUpdate(activity), updater.offerRecommendedUpdate(activity))

        assertEquals(listOf(false, false) to emptyList<Int>(), shown to startedFlows)
    }

    @Test
    fun `nothing is shown when Google Play cannot be asked`() = runTest {
        every { appUpdateManager.appUpdateInfo } returns failed(IllegalStateException("The app is not owned by any user on this device"))

        val shown = listOf(updater.showRequiredUpdate(activity), updater.offerRecommendedUpdate(activity))

        assertEquals(listOf(false, false) to emptyList<Int>(), shown to startedFlows)
    }

    // Google Play keeps downloading after the user leaves the app, and its progress screen has to come back with them.
    @Test
    fun `a required update the user accepted is continued`() = runTest {
        googlePlayReports(UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS, allowedTypes = emptySet())

        val shown = updater.showRequiredUpdate(activity)

        assertEquals(true to listOf(AppUpdateType.IMMEDIATE), shown to startedFlows)
    }

    // Reopening Google Play's screen each time the user dismisses it would leave them no way to read why they are blocked.
    @Test
    fun `the blocked app opens Google Play's screen once and then leaves it to the user`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        updater.offerRequiredUpdate(activity)
        updater.offerRequiredUpdate(activity)

        assertEquals(listOf(AppUpdateType.IMMEDIATE), startedFlows)
    }

    @Test
    fun `the blocked app continues an update the user accepted`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)
        updater.offerRequiredUpdate(activity)
        googlePlayReports(UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS)

        updater.offerRequiredUpdate(activity)

        assertEquals(listOf(AppUpdateType.IMMEDIATE, AppUpdateType.IMMEDIATE), startedFlows)
    }

    @Test
    fun `the blocked app opens Google Play's screen once the update reaches this user`() = runTest {
        googlePlayReports(UpdateAvailability.UPDATE_NOT_AVAILABLE)
        updater.offerRequiredUpdate(activity)
        googlePlayReports(UpdateAvailability.UPDATE_AVAILABLE)

        updater.offerRequiredUpdate(activity)

        assertEquals(listOf(AppUpdateType.IMMEDIATE), startedFlows)
    }

    private fun googlePlayReports(
        availability: Int,
        allowedTypes: Set<Int> = setOf(AppUpdateType.IMMEDIATE, AppUpdateType.FLEXIBLE),
        installStatus: Int = InstallStatus.UNKNOWN,
    ) {
        val update = mockk<AppUpdateInfo> {
            every { updateAvailability() } returns availability
            every { isUpdateTypeAllowed(any<Int>()) } answers { firstArg<Int>() in allowedTypes }
            every { installStatus() } returns installStatus
        }
        every { appUpdateManager.appUpdateInfo } returns succeeded(update)
    }

    private fun succeeded(update: AppUpdateInfo): Task<AppUpdateInfo> = completed {
        every { isSuccessful } returns true
        every { exception } returns null
        every { result } returns update
    }

    private fun failed(error: Exception): Task<AppUpdateInfo> = completed {
        every { isSuccessful } returns false
        every { exception } returns error
    }

    private fun completed(outcome: Task<AppUpdateInfo>.() -> Unit): Task<AppUpdateInfo> {
        val task = mockk<Task<AppUpdateInfo>>(block = outcome)
        every { task.addOnCompleteListener(any<OnCompleteListener<AppUpdateInfo>>()) } answers {
            firstArg<OnCompleteListener<AppUpdateInfo>>().onComplete(task)
            task
        }
        every { task.addOnCanceledListener(any<OnCanceledListener>()) } returns task
        return task
    }

    private companion object {
        const val APP = "io.parity.polkadotapp"
        const val GOOGLE_PLAY_STORE = "com.android.vending"
    }
}
