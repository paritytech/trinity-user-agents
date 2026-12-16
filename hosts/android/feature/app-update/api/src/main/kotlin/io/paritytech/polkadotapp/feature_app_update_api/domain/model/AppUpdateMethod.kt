package io.paritytech.polkadotapp.feature_app_update_api.domain.model

/** How this install gets a newer build. */
sealed interface AppUpdateMethod {
    /** Google Play installed the app and updates it in place, through its own screens. */
    data object GooglePlay : AppUpdateMethod

    /** The app shows its own prompt, whose update button opens [url] when there is one. */
    data class Link(val url: String?) : AppUpdateMethod
}
