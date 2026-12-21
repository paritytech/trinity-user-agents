package io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.models

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.design.theme.AppTheme
import kotlinx.collections.immutable.ImmutableList

@Immutable
data class ThemeUiState(
    val selectedTheme: AppTheme,
    val availableThemes: ImmutableList<AppTheme>
)
