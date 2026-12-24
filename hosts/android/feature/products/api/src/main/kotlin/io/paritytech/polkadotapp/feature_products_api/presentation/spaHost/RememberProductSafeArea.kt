package io.paritytech.polkadotapp.feature_products_api.presentation.spaHost

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.systemBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.currentStateAsState
import io.paritytech.polkadotapp.common.presentation.tabbar.LocalTabBarHiddenFraction
import io.paritytech.polkadotapp.common.presentation.tabbar.LocalTabBarVisibility
import io.paritytech.polkadotapp.common.presentation.tabbar.TabBarMode
import io.paritytech.polkadotapp.design.components.navigationbar.LocalAppNavigationBarInsets

/**
 * The safe area to hand to [ProductWebViewHost] for a product that fills the screen.
 *
 * @param overlayTop height in pixels of what the host draws over the product below the system areas.
 * @param overlaySettled false while that overlay is moving; the product keeps the last settled value until it is true.
 */
@Composable
fun rememberProductSafeArea(overlayTop: Int, overlaySettled: Boolean): ProductSafeArea {
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current
    val tabBarHiddenFraction = LocalTabBarHiddenFraction.current.collectAsStateWithLifecycle()
    val settledTabBarHiddenFraction by remember(tabBarHiddenFraction) {
        derivedStateOf { tabBarHiddenFraction.value.takeIf(::tabBarSettled) }
    }
    val tabBarMode = LocalTabBarVisibility.current?.mode?.collectAsStateWithLifecycle()?.value ?: TabBarMode.Absent
    val lifecycleState by LocalLifecycleOwner.current.lifecycle.currentStateAsState()

    val candidate = productSafeArea(
        ProductSafeAreaSources(
            systemBars = WindowInsets.systemBars.edges(density, layoutDirection),
            cutout = WindowInsets.displayCutout.edges(density, layoutDirection),
            tabBarRestingHeight = LocalAppNavigationBarInsets.current.getBottom(density),
            tabBarShown = tabBarMode.showsBar,
            tabBarHiddenFraction = settledTabBarHiddenFraction ?: 1f,
            overlayTop = overlayTop,
        )
    )
    val held = remember { mutableStateOf<ProductSafeArea?>(null) }
    val safeArea = heldProductSafeArea(
        held = held.value,
        candidate = candidate,
        settled = overlaySettled && settledTabBarHiddenFraction != null,
        resumed = lifecycleState.isAtLeast(Lifecycle.State.RESUMED),
    )
    SideEffect { held.value = safeArea }
    return safeArea
}

private fun WindowInsets.edges(density: Density, layoutDirection: LayoutDirection) = WindowEdges(
    left = getLeft(density, layoutDirection),
    top = getTop(density),
    right = getRight(density, layoutDirection),
    bottom = getBottom(density),
)
