package io.paritytech.polkadotapp.app.root.presentation.debug

import kotlinx.coroutines.flow.StateFlow

interface DebugMenuContract {
    val state: StateFlow<DebugMenuState>

    fun onBackClick()

    fun onShareLogsClick()

    fun onCopyWalletAccountClick()

    fun onCopyWalletMnemonicClick()

    fun onProductBotsClick()

    fun onFeatureFlagsClick()

    fun onPocketFacePreviewClick()

    fun onOpenSpaBrowserClick()

    fun onSpaBrowserUrlEntered(url: String)

    fun onSpaBrowserDialogDismissed()

    fun onOpenDevServerClick()

    fun onDevServerAddressEntered(address: String)

    fun onDevServerDialogDismissed()

    fun onClearDotNsCacheClick()

    fun onClearJWTTokenClick()

    fun onCoinageDebugWidgetsToggled(enabled: Boolean)

    fun onLightClientToggled(enabled: Boolean)

    fun onLightClientRestartConfirmed()

    fun onLightClientRestartCancelled()

    fun onMinimalOnboardingToggled(enabled: Boolean)
}
