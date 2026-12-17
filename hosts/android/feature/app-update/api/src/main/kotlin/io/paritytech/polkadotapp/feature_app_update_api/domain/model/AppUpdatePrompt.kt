package io.paritytech.polkadotapp.feature_app_update_api.domain.model

sealed interface AppUpdatePrompt {
    data object None : AppUpdatePrompt

    data class Recommended(val latestBuild: Long, val updateUrl: String?) : AppUpdatePrompt

    data class Required(val updateUrl: String?) : AppUpdatePrompt
}
