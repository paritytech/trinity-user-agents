package io.paritytech.polkadotapp.feature_usernames_api.data

/** Whether onboarding asks for the name and the theme on one screen (Minimal) rather than the theme first. */
interface MinimalOnboardingSettings {
    fun isEnabled(): Boolean

    fun setEnabled(enabled: Boolean)
}
