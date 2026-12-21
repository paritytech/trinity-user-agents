package io.paritytech.polkadotapp.design.theme

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dagger.hilt.android.EntryPointAccessors
import io.paritytech.polkadotapp.design.configs.materialShapes
import io.paritytech.polkadotapp.designsystem.borders.LocalPolkadotBorders
import io.paritytech.polkadotapp.designsystem.borders.PolkadotBorders
import io.paritytech.polkadotapp.designsystem.borders.PolkadotDefaultBorders
import io.paritytech.polkadotapp.designsystem.colors.LocalPolkadotColors
import io.paritytech.polkadotapp.designsystem.colors.PolkadotColorsPalette
import io.paritytech.polkadotapp.designsystem.radii.LocalPolkadotRadii
import io.paritytech.polkadotapp.designsystem.radii.PolkadotDefaultRadii
import io.paritytech.polkadotapp.designsystem.radii.PolkadotRadii
import io.paritytech.polkadotapp.designsystem.shapes.LocalPolkadotShapes
import io.paritytech.polkadotapp.designsystem.shapes.PolkadotDefaultShapes
import io.paritytech.polkadotapp.designsystem.shapes.PolkadotShapes
import io.paritytech.polkadotapp.designsystem.spacings.LocalPolkadotSpacings
import io.paritytech.polkadotapp.designsystem.spacings.PolkadotDefaultSpacings
import io.paritytech.polkadotapp.designsystem.spacings.PolkadotSpacings
import io.paritytech.polkadotapp.designsystem.themes.PolkadotAppTheme
import io.paritytech.polkadotapp.designsystem.typography.LocalPolkadotTypography
import io.paritytech.polkadotapp.designsystem.typography.PolkadotDefaultTypography
import io.paritytech.polkadotapp.designsystem.typography.PolkadotTypography
import kotlinx.coroutines.flow.MutableStateFlow

@Composable
fun PolkadotTheme(
    content: @Composable () -> Unit
) {
    val selector = rememberAppThemeSelector()
    val theme by selector.selectedTheme.collectAsStateWithLifecycle()

    val activity = LocalActivity.current
    if (activity != null) {
        val systemBarsAppearance = rememberSystemBarsAppearanceStateHolder()
        val forceDarkBackground by systemBarsAppearance.forceDarkBackground.collectAsStateWithLifecycle()
        val pageUnderStatusBarDark by systemBarsAppearance.pageUnderStatusBarDark.collectAsStateWithLifecycle()
        val lightNavigationBarIcons = !theme.isDark && !forceDarkBackground
        val lightStatusBarIcons = !(pageUnderStatusBarDark ?: theme.isDark) && !forceDarkBackground

        SideEffect {
            val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
            controller.isAppearanceLightStatusBars = lightStatusBarIcons
            controller.isAppearanceLightNavigationBars = lightNavigationBarIcons
        }
    }

    PolkadotTheme(theme = theme, content = content)
}

@Composable
fun PolkadotTheme(
    theme: AppTheme,
    content: @Composable () -> Unit
) {
    PolkadotTheme(colors = theme.colors(), typography = PolkadotDefaultTypography(), content = content)
}

@Composable
fun PolkadotTheme(
    theme: PolkadotAppTheme,
    content: @Composable () -> Unit
) {
    PolkadotTheme(colors = theme.colors(), typography = theme.typography(), content = content)
}

@Composable
private fun PolkadotTheme(
    colors: PolkadotColorsPalette,
    typography: PolkadotTypography,
    content: @Composable () -> Unit
) {
    val spacings: PolkadotSpacings = PolkadotDefaultSpacings()
    val radii: PolkadotRadii = PolkadotDefaultRadii()
    val shapes: PolkadotShapes = PolkadotDefaultShapes()
    val borders: PolkadotBorders = PolkadotDefaultBorders()

    val textSelectionColors = TextSelectionColors(
        handleColor = colors.fg.tertiary,
        backgroundColor = colors.fg.primary.copy(alpha = 0.34f)
    )

    MaterialTheme(
        colorScheme = colors.toMaterialColorScheme(),
        typography = typography.toMaterialTypography(),
        shapes = materialShapes()
    ) {
        CompositionLocalProvider(
            LocalPolkadotColors provides colors,
            LocalPolkadotTypography provides typography,
            LocalPolkadotSpacings provides spacings,
            LocalPolkadotRadii provides radii,
            LocalPolkadotShapes provides shapes,
            LocalPolkadotBorders provides borders,
            LocalIndication provides ripple(color = colors.fg.primary),
            LocalContentColor provides colors.fg.primary,
            LocalTextStyle provides typography.body.medium,
            LocalTextSelectionColors provides textSelectionColors
        ) {
            content()
        }
    }
}

@Composable
fun ForceDarkBackgroundSystemBarsEffect() {
    val systemBarsAppearance = rememberSystemBarsAppearanceStateHolder()

    DisposableEffect(systemBarsAppearance) {
        systemBarsAppearance.acquireForceDarkBackground()

        onDispose {
            systemBarsAppearance.releaseForceDarkBackground()
        }
    }
}

@Composable
fun PageUnderStatusBarEffect(dark: Boolean?) {
    val systemBarsAppearance = rememberSystemBarsAppearanceStateHolder()

    DisposableEffect(systemBarsAppearance, dark) {
        systemBarsAppearance.setPageUnderStatusBarDark(dark)

        onDispose {
            systemBarsAppearance.setPageUnderStatusBarDark(null)
        }
    }
}

@Composable
private fun rememberSystemBarsAppearanceStateHolder(): SystemBarsAppearanceStateHolder {
    if (LocalInspectionMode.current) return remember { SystemBarsAppearanceStateHolder() }

    val context = LocalContext.current
    return remember(context) {
        EntryPointAccessors
            .fromApplication(context.applicationContext, AppThemeSelectorEntryPoint::class.java)
            .systemBarsAppearanceStateHolder()
    }
}

@Composable
private fun rememberAppThemeSelector(): AppThemeSelector {
    if (LocalInspectionMode.current) return DefaultAppThemeSelector

    val context = LocalContext.current
    return remember(context) {
        EntryPointAccessors
            .fromApplication(context.applicationContext, AppThemeSelectorEntryPoint::class.java)
            .appThemeSelector()
    }
}

private object DefaultAppThemeSelector : AppThemeSelector {
    override val selectedTheme = MutableStateFlow(AppTheme.DEFAULT)
    override fun select(theme: AppTheme) = Unit
}

object PolkadotTheme {
    val colors: PolkadotColorsPalette
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotColors.current

    val typography: PolkadotTypography
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotTypography.current

    val spacings: PolkadotSpacings
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotSpacings.current

    val radii: PolkadotRadii
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotRadii.current

    val shapes: PolkadotShapes
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotShapes.current

    val borders: PolkadotBorders
        @Composable
        @ReadOnlyComposable
        get() = LocalPolkadotBorders.current
}

private fun PolkadotColorsPalette.toMaterialColorScheme(): ColorScheme = ColorScheme(
    primary = bg.action.primary,
    onPrimary = fg.primaryInverted,
    primaryContainer = bg.surface.container,
    onPrimaryContainer = fg.primary,
    inversePrimary = fg.primaryInverted,
    secondary = bg.surface.container,
    onSecondary = fg.secondary,
    secondaryContainer = bg.surface.nested,
    onSecondaryContainer = fg.primary,
    tertiary = bg.action.tertiary,
    onTertiary = fg.tertiary,
    tertiaryContainer = bg.surface.container,
    onTertiaryContainer = fg.tertiary,
    background = bg.surface.main,
    onBackground = fg.primary,
    surface = bg.surface.main,
    onSurface = fg.primary,
    surfaceVariant = bg.surface.container,
    onSurfaceVariant = fg.primary,
    surfaceTint = fg.tertiary,
    inverseSurface = bg.surface.containerInverted,
    inverseOnSurface = fg.primaryInverted,
    error = fg.error,
    onError = fg.primaryInverted,
    errorContainer = bg.status.error,
    onErrorContainer = fg.primary,
    outline = stroke.primary,
    outlineVariant = stroke.secondary,
    scrim = bg.surface.overlay,
    surfaceBright = bg.surface.main,
    surfaceDim = bg.surface.main,
    surfaceContainer = bg.surface.container,
    surfaceContainerHigh = bg.surface.container,
    surfaceContainerHighest = bg.surface.container,
    surfaceContainerLow = bg.surface.nested,
    surfaceContainerLowest = bg.surface.nested
)

private fun PolkadotTypography.toMaterialTypography(): Typography = Typography(
    displayLarge = display.large,
    displayMedium = display.medium,
    displaySmall = display.small,
    headlineLarge = headline.large,
    headlineMedium = headline.medium,
    headlineSmall = headline.small,
    titleLarge = title.large,
    titleMedium = title.medium,
    titleSmall = title.small,
    bodyLarge = body.large,
    bodyMedium = body.medium,
    bodySmall = body.small,
    labelLarge = label.medium,
    labelMedium = label.medium,
    labelSmall = label.small
)
