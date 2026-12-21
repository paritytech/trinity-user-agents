package io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.themeLine.PolkadotThemeLine
import io.paritytech.polkadotapp.design.components.themeLine.ThemeLineLabels
import io.paritytech.polkadotapp.design.components.themeLine.rememberThemeLineState
import io.paritytech.polkadotapp.design.theme.AppTheme
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_api.presentation.TextMessageDrawer
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose.components.Footer
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose.components.TemplateMessages
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose.components.ThemePicker
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose.components.ThemeRevealBox
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.compose.components.rememberThemeRevealState
import io.paritytech.polkadotapp.feature_settings_impl.presentation.theme.models.ThemeUiState
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
internal fun ThemeScreenContent(
    state: ThemeUiState,
    messageDrawer: TextMessageDrawer,
    onThemeSelected: (AppTheme) -> Unit,
    showsThemeLine: Boolean = false,
    topBar: (@Composable () -> Unit)? = null,
    onConfirm: (() -> Unit)? = null
) {
    val revealState = rememberThemeRevealState()

    ThemeRevealBox(
        state = revealState,
        modifier = Modifier.fillMaxSize()
    ) {
        PolkadotSurface(
            color = PolkadotTheme.colors.bg.surface.nested
        ) {
            Column(
                modifier = Modifier.fillMaxSize()
            ) {
                topBar?.invoke()

                Box(
                    modifier = Modifier.weight(1f),
                    contentAlignment = Alignment.Center
                ) {
                    TemplateMessages(messageDrawer)
                }

                if (showsThemeLine) {
                    ThemeLine(
                        selectedTheme = state.selectedTheme,
                        onThemeSettled = { theme, knobCenter ->
                            revealState.reveal(knobCenter) { onThemeSelected(theme) }
                        }
                    )
                } else {
                    ThemePicker(
                        themes = state.availableThemes,
                        selectedTheme = state.selectedTheme,
                        onThemeSelected = { theme, center ->
                            if (theme != state.selectedTheme) {
                                revealState.reveal(center) { onThemeSelected(theme) }
                            }
                        }
                    )
                }

                VerticalSpacer { mediumIncreased }

                Footer(onConfirm)
            }
        }
    }
}

@Composable
private fun ThemeLine(
    selectedTheme: AppTheme,
    onThemeSettled: (AppTheme, knobCenter: Offset) -> Unit
) {
    var knobCenter by remember { mutableStateOf(Offset.Zero) }
    val lineState = rememberThemeLineState(selectedTheme) { theme -> onThemeSettled(theme, knobCenter) }

    PolkadotThemeLine(
        state = lineState,
        labels = ThemeLineLabels(
            colour = stringResource(RCommon.string.settings_theme_line_colour),
            light = stringResource(RCommon.string.settings_theme_line_light),
            dark = stringResource(RCommon.string.settings_theme_line_dark)
        ),
        modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large),
        onKnobPositioned = { knobCenter = it }
    )
}
