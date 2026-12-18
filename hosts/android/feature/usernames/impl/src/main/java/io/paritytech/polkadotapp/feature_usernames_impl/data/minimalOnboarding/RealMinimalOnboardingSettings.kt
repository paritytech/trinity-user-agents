package io.paritytech.polkadotapp.feature_usernames_impl.data.minimalOnboarding

import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_usernames_api.data.MinimalOnboardingSettings
import javax.inject.Inject

private const val KEY_ENABLED = "minimal_onboarding_enabled"

class RealMinimalOnboardingSettings @Inject constructor(
    private val preferences: Preferences
) : MinimalOnboardingSettings {
    override fun isEnabled(): Boolean = preferences.getBoolean(KEY_ENABLED, true)

    override fun setEnabled(enabled: Boolean) = preferences.putBoolean(KEY_ENABLED, enabled)
}
