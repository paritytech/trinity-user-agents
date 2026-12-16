package io.paritytech.polkadotapp.feature_app_update_impl.domain

import android.content.Context
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdateMethod
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class RealAppUpdatePromptServiceTest {
    private val minimumBuild = MutableStateFlow("")
    private val latestBuild = MutableStateFlow("")
    private val updateUrl = MutableStateFlow(TESTER_PAGE)

    // The names the nightly workflow writes for Android. iOS has keys of its own under the same conditions.
    private val remoteConfigService = mockk<RemoteConfigService> {
        every { observeString("app_update_minimum_build_android") } returns minimumBuild
        every { observeString("app_update_latest_build_android") } returns latestBuild
        every { observeString("app_update_url_android") } returns updateUrl
    }
    private val googlePlayUpdater = mockk<GooglePlayUpdater> {
        every { installedThisApp } returns false
    }

    private fun serviceOn(installedBuild: Long) = RealAppUpdatePromptService(
        context = mockk<Context> {
            every { packageName } returns PACKAGE
            every { packageManager.getPackageInfo(PACKAGE, 0) } returns mockk {
                every { longVersionCode } returns installedBuild
            }
        },
        remoteConfigService = remoteConfigService,
        googlePlayUpdater = googlePlayUpdater,
    )

    private suspend fun promptFor(installedBuild: Long) = serviceOn(installedBuild).observe().first()

    @Test
    fun `a build below the minimum must update`() = runTest {
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        assertEquals(AppUpdatePrompt.Required(TESTER_LINK), promptFor(1119))
    }

    @Test
    fun `a build at the minimum but below the latest is offered the update`() = runTest {
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        assertEquals(AppUpdatePrompt.Recommended(latestBuild = 1121, method = TESTER_LINK), promptFor(1120))
    }

    @Test
    fun `the latest build is not prompted`() = runTest {
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        assertEquals(AppUpdatePrompt.None, promptFor(1121))
    }

    // A local build carries a number no nightly has reached yet.
    @Test
    fun `a build above the latest is not prompted`() = runTest {
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        assertEquals(AppUpdatePrompt.None, promptFor(5000))
    }

    // Apps without their own condition get the template defaults, which must never prompt.
    @Test
    fun `missing values never prompt`() = runTest {
        assertEquals(AppUpdatePrompt.None, promptFor(28))
    }

    @Test
    fun `values that are not whole numbers count as no threshold`() = runTest {
        minimumBuild.value = "7.0"
        latestBuild.value = "-5"

        assertEquals(AppUpdatePrompt.None, promptFor(1))
    }

    @Test
    fun `a malformed latest does not hide a required update`() = runTest {
        minimumBuild.value = " 1120 "
        latestBuild.value = "soon"

        assertEquals(AppUpdatePrompt.Required(TESTER_LINK), promptFor(1119))
    }

    @Test
    fun `an update url that is not a web link is dropped`() = runTest {
        minimumBuild.value = "1120"

        for (url in listOf("", "not a link", "ftp://example.com/app", "https://")) {
            updateUrl.value = url

            assertEquals(url, AppUpdatePrompt.Required(AppUpdateMethod.Link(url = null)), promptFor(1119))
        }
    }

    // Google Play cannot update an install it did not make, and a link cannot update one it did.
    @Test
    fun `an install made by Google Play updates through Google Play`() = runTest {
        every { googlePlayUpdater.installedThisApp } returns true
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        assertEquals(
            listOf(
                AppUpdatePrompt.Required(AppUpdateMethod.GooglePlay),
                AppUpdatePrompt.Recommended(latestBuild = 1121, method = AppUpdateMethod.GooglePlay),
            ),
            listOf(promptFor(1119), promptFor(1120)),
        )
    }

    // Remote Config pushes changes to a running app; lowering the minimum must lift the block.
    @Test
    fun `a lowered minimum lifts the block without a restart`() = runTest {
        minimumBuild.value = "1120"
        val prompts = serviceOn(installedBuild = 1119).observe()
        assertEquals(AppUpdatePrompt.Required(TESTER_LINK), prompts.first())

        minimumBuild.value = "1110"

        assertEquals(AppUpdatePrompt.None, prompts.first())
    }

    @Test
    fun `a dismissed update stays hidden until a newer build is offered`() = runTest {
        minimumBuild.value = "1110"
        latestBuild.value = "1120"

        val service = serviceOn(installedBuild = 1110)

        service.dismissRecommended(latestBuild = 1120)
        val afterDismiss = service.observe().first()
        latestBuild.value = "1121"
        val afterNewerNightly = service.observe().first()

        assertEquals(
            listOf(AppUpdatePrompt.None, AppUpdatePrompt.Recommended(latestBuild = 1121, method = TESTER_LINK)),
            listOf(afterDismiss, afterNewerNightly),
        )
    }

    @Test
    fun `dismissing does not hide a required update`() = runTest {
        minimumBuild.value = "1120"
        latestBuild.value = "1121"

        val service = serviceOn(installedBuild = 1119)

        service.dismissRecommended(latestBuild = 1121)

        assertEquals(AppUpdatePrompt.Required(TESTER_LINK), service.observe().first())
    }

    private companion object {
        const val PACKAGE = "io.parity.polkadotapp.nightly"
        const val TESTER_PAGE = "https://appdistribution.firebase.google.com/testerapps/example"
        val TESTER_LINK = AppUpdateMethod.Link(TESTER_PAGE)
    }
}
