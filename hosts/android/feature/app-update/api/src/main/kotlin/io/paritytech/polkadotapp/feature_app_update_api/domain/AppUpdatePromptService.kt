package io.paritytech.polkadotapp.feature_app_update_api.domain

import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import kotlinx.coroutines.flow.Flow

interface AppUpdatePromptService {
    /**
     * The prompt the installed build calls for, from the update builds Remote Config publishes for this app, as
     * described in docs/DEPLOYMENT.md. A value that is missing or not a whole number is no threshold, so the app
     * never blocks on a bad or absent configuration.
     */
    fun observe(): Flow<AppUpdatePrompt>

    /** Hides the recommended prompt for [latestBuild] until the app is next launched. */
    fun dismissRecommended(latestBuild: Long)

    /**
     * Shows no prompt until the app is next launched, for UI automation builds whose build number is not a
     * nightly's.
     */
    fun disable()
}
