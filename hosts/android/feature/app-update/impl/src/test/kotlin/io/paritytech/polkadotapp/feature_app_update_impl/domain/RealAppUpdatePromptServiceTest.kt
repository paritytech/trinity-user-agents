package io.paritytech.polkadotapp.feature_app_update_impl.domain

import android.content.Context
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig

class RealAppUpdatePromptServiceTest {
    private val minimumBuild = MutableStateFlow(0L)
    private val latestBuild = MutableStateFlow(0L)
    private val updateUrl = MutableStateFlow(TESTER_PAGE)

    // The keys the nightly workflow writes for Android. iOS has keys of its own under the same conditions.
    private val remoteConfigService = mockk<RemoteConfigService> {
        every { observeLong(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID) } returns minimumBuild
        every { observeLong(CoreRemoteConfig.APP_UPDATE_LATEST_BUILD_ANDROID) } returns latestBuild
        every { observeString(CoreRemoteConfig.APP_UPDATE_URL_ANDROID) } returns updateUrl
    }

    private fun serviceOn(installedBuild: Long) = RealAppUpdatePromptService(
        context = mockk<Context> {
            every { packageName } returns PACKAGE
            every { packageManager.getPackageInfo(PACKAGE, 0) } returns mockk {
                every { longVersionCode } returns installedBuild
            }
        },
        remoteConfigService = remoteConfigService,
    )

    private suspend fun promptFor(installedBuild: Long) = serviceOn(installedBuild).observe().first()

    @Test
    fun `a build below the minimum must update`() = runTest {
        minimumBuild.value = 1120
        latestBuild.value = 1121

        assertEquals(AppUpdatePrompt.Required(TESTER_PAGE), promptFor(1119))
    }

    @Test
    fun `a build at the minimum but below the latest is offered the update`() = runTest {
        minimumBuild.value = 1120
        latestBuild.value = 1121

        assertEquals(AppUpdatePrompt.Recommended(latestBuild = 1121, updateUrl = TESTER_PAGE), promptFor(1120))
    }

    @Test
    fun `the latest build is not prompted`() = runTest {
        minimumBuild.value = 1120
        latestBuild.value = 1121

        assertEquals(AppUpdatePrompt.None, promptFor(1121))
    }

    // A local build carries a number no nightly has reached yet.
    @Test
    fun `a build above the latest is not prompted`() = runTest {
        minimumBuild.value = 1120
        latestBuild.value = 1121

        assertEquals(AppUpdatePrompt.None, promptFor(5000))
    }

    // Apps without their own condition get the template defaults, which must never prompt.
    @Test
    fun `missing values never prompt`() = runTest {
        assertEquals(AppUpdatePrompt.None, promptFor(28))
    }

    // The core hands over any whole number Remote Config holds, and one below zero names no build.
    @Test
    fun `negative values count as no threshold`() = runTest {
        minimumBuild.value = -7
        latestBuild.value = -5

        assertEquals(AppUpdatePrompt.None, promptFor(1))
    }

    // The core reads a latest build that is not a whole number as not configured.
    @Test
    fun `a latest build that is not configured does not hide a required update`() = runTest {
        minimumBuild.value = 1120

        assertEquals(AppUpdatePrompt.Required(TESTER_PAGE), promptFor(1119))
    }

    @Test
    fun `an update url that is not a web link is dropped`() = runTest {
        minimumBuild.value = 1120

        for (url in listOf("", "not a link", "ftp://example.com/app", "https://")) {
            updateUrl.value = url

            assertEquals(url, AppUpdatePrompt.Required(updateUrl = null), promptFor(1119))
        }
    }

    // Remote Config pushes changes to a running app; lowering the minimum must lift the block.
    @Test
    fun `a lowered minimum lifts the block without a restart`() = runTest {
        minimumBuild.value = 1120
        val prompts = serviceOn(installedBuild = 1119).observe()
        assertEquals(AppUpdatePrompt.Required(TESTER_PAGE), prompts.first())

        minimumBuild.value = 1110

        assertEquals(AppUpdatePrompt.None, prompts.first())
    }

    @Test
    fun `a dismissed update stays hidden until a newer build is offered`() = runTest {
        minimumBuild.value = 1110
        latestBuild.value = 1120

        val service = serviceOn(installedBuild = 1110)

        service.dismissRecommended(latestBuild = 1120)
        val afterDismiss = service.observe().first()
        latestBuild.value = 1121
        val afterNewerNightly = service.observe().first()

        assertEquals(
            listOf(AppUpdatePrompt.None, AppUpdatePrompt.Recommended(latestBuild = 1121, updateUrl = TESTER_PAGE)),
            listOf(afterDismiss, afterNewerNightly),
        )
    }

    @Test
    fun `dismissing does not hide a required update`() = runTest {
        minimumBuild.value = 1120
        latestBuild.value = 1121

        val service = serviceOn(installedBuild = 1119)

        service.dismissRecommended(latestBuild = 1121)

        assertEquals(AppUpdatePrompt.Required(TESTER_PAGE), service.observe().first())
    }

    // The e2e build carries the default build number, below every nightly, and switches the prompt off at launch.
    @Test
    fun `a disabled prompt offers no update and blocks nothing`() = runTest {
        latestBuild.value = 1121
        val service = serviceOn(installedBuild = 28)
        val prompts = service.observe()
        val beforeDisable = prompts.first()

        service.disable()
        val belowLatest = prompts.first()
        minimumBuild.value = 1120
        val belowMinimum = prompts.first()

        assertEquals(
            listOf(
                AppUpdatePrompt.Recommended(latestBuild = 1121, updateUrl = TESTER_PAGE),
                AppUpdatePrompt.None,
                AppUpdatePrompt.None,
            ),
            listOf(beforeDisable, belowLatest, belowMinimum),
        )
    }

    private companion object {
        const val PACKAGE = "io.parity.polkadotapp.nightly"
        const val TESTER_PAGE = "https://appdistribution.firebase.google.com/testerapps/example"
    }
}
