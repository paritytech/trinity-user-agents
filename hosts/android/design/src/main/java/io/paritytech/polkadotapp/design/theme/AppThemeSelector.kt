package io.paritytech.polkadotapp.design.theme

import kotlinx.coroutines.flow.StateFlow

interface AppThemeSelector {
    val selectedTheme: StateFlow<AppTheme>

    fun select(theme: AppTheme)
}
