package io.paritytech.polkadotapp.app.root.domain.update

import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import java.net.URI
import javax.inject.Inject
import javax.inject.Singleton

sealed interface AppUpdatePrompt {
    data object None : AppUpdatePrompt

    data class Recommended(val latestBuild: Long, val updateUrl: String?) : AppUpdatePrompt

    data class Required(val updateUrl: String?) : AppUpdatePrompt
}

/**
 * Compares the installed build with the update builds Remote Config publishes for this app, as described in
 * docs/app-update-prompt.md. A value that is missing or not a whole number is no threshold, so the app never
 * blocks on a bad or absent configuration.
 */
@Singleton
class AppUpdatePromptService @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
) {
    // Held for the process rather than the screen, so "Later" lasts until the app is next launched.
    private val dismissedLatestBuild = MutableStateFlow<Long?>(null)

    fun observe(installedBuild: Long): Flow<AppUpdatePrompt> = combine(
        remoteConfigService.observeString(MINIMUM_BUILD_KEY),
        remoteConfigService.observeString(LATEST_BUILD_KEY),
        remoteConfigService.observeString(UPDATE_URL_KEY),
        dismissedLatestBuild,
    ) { minimumBuild, latestBuild, updateUrl, dismissedBuild ->
        val latest = latestBuild.asBuildNumber()
        val webLink = updateUrl.asWebLinkOrNull()
        when {
            installedBuild < minimumBuild.asBuildNumber() -> AppUpdatePrompt.Required(webLink)
            installedBuild < latest && latest != dismissedBuild -> AppUpdatePrompt.Recommended(latest, webLink)
            else -> AppUpdatePrompt.None
        }
    }

    fun dismissRecommended(latestBuild: Long) {
        dismissedLatestBuild.value = latestBuild
    }

    private companion object {
        const val MINIMUM_BUILD_KEY = "app_update_minimum_build_android"
        const val LATEST_BUILD_KEY = "app_update_latest_build_android"
        const val UPDATE_URL_KEY = "app_update_url_android"
    }
}

private val WholeNumber = Regex("\\d+")
private val WebSchemes = setOf("https", "http")

private fun String.asBuildNumber(): Long = trim().takeIf(WholeNumber::matches)?.toLongOrNull() ?: 0

private fun String.asWebLinkOrNull(): String? {
    val link = trim()
    val uri = runCatching { URI(link) }.getOrNull() ?: return null
    return link.takeIf { uri.scheme in WebSchemes && !uri.host.isNullOrEmpty() }
}
