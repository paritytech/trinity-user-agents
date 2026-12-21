package io.paritytech.polkadotapp.feature_settings_impl.presentation.theme

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.design.theme.AppTheme
import io.paritytech.polkadotapp.design.theme.AppThemeSelector
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.models.ThemeUiState
import kotlinx.collections.immutable.persistentListOf
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class ThemeViewModel @Inject constructor(
    private val router: SettingsRouter,
    private val appThemeSelector: AppThemeSelector
) : BaseViewModel() {
    private val availableThemes = persistentListOf(
        AppTheme.Berlin(night = true),
        AppTheme.Berlin(night = false),
        AppTheme.Designed.Lisbon,
        AppTheme.Designed.Malta,
        AppTheme.Designed.Tokyo
    )

    val state: StateFlow<ThemeUiState> = appThemeSelector.selectedTheme
        .map { selected ->
            ThemeUiState(
                selectedTheme = selected,
                availableThemes = availableThemes
            )
        }
        .stateIn(
            scope = this,
            started = SharingStarted.Eagerly,
            initialValue = ThemeUiState(
                selectedTheme = appThemeSelector.selectedTheme.value,
                availableThemes = availableThemes
            )
        )

    fun onThemeSelected(theme: AppTheme) {
        if (theme == state.value.selectedTheme) return
        appThemeSelector.select(theme)
    }

    fun onBackClick() {
        router.back()
    }

    fun confirm() {
        router.openClaimUsername()
    }
}
