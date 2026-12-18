package io.paritytech.polkadotapp.app.root.presentation.debug

import androidx.compose.runtime.Immutable

@Immutable
data class DebugMenuState(
    val isSharingLogs: Boolean = false,
    val showSpaBrowserDialog: Boolean = false,
    val devServerAvailable: Boolean = false,
    val showDevServerDialog: Boolean = false,
    val hasJWTToken: Boolean = false,
    val coinageDebugWidgetsEnabled: Boolean = true,
    val lightClientEnabled: Boolean = false,
    val minimalOnboardingEnabled: Boolean = true,
    /** Non-null while the light client restart prompt is up; the value to restore if it is declined. */
    val lightClientRestartRevertsTo: Boolean? = null,
)
