package io.paritytech.polkadotapp.feature_products_api.presentation.spaHost

import kotlin.math.max

internal data class WindowEdges(val left: Int, val top: Int, val right: Int, val bottom: Int)

data class ProductSafeArea(val left: Int, val top: Int, val right: Int, val bottom: Int)

internal data class ProductSafeAreaSources(
    val systemBars: WindowEdges,
    val cutout: WindowEdges,
    val tabBarRestingHeight: Int,
    val tabBarShown: Boolean,
    val tabBarHiddenFraction: Float,
    val overlayTop: Int,
)

internal data class WebViewWindowInsets(
    val statusBars: WindowEdges,
    val navigationBars: WindowEdges,
    val captionBar: WindowEdges,
    val displayCutout: WindowEdges,
    val ime: WindowEdges,
)

// Pixels. `systemBars` must already contain the host status strip.
internal fun productSafeArea(sources: ProductSafeAreaSources): ProductSafeArea {
    val system = with(sources) {
        WindowEdges(
            left = max(systemBars.left, cutout.left),
            top = max(systemBars.top, cutout.top),
            right = max(systemBars.right, cutout.right),
            bottom = max(systemBars.bottom, cutout.bottom),
        )
    }
    val tabBarAtRest = sources.tabBarShown && sources.tabBarHiddenFraction == 0f && sources.tabBarRestingHeight > 0
    return ProductSafeArea(
        left = system.left,
        top = system.top + sources.overlayTop,
        right = system.right,
        // The resting height is measured from the screen edge, so it already covers the system navigation area.
        bottom = if (tabBarAtRest) sources.tabBarRestingHeight else system.bottom,
    )
}

internal fun tabBarSettled(hiddenFraction: Float): Boolean = hiddenFraction == 0f || hiddenFraction == 1f

internal fun heldProductSafeArea(
    held: ProductSafeArea?,
    candidate: ProductSafeArea,
    settled: Boolean,
    resumed: Boolean,
): ProductSafeArea = if (held == null || (settled && resumed && candidate != noProductSafeArea)) candidate else held

// A popped screen still reads as resumed while its window insets already read all zero.
private val noProductSafeArea = ProductSafeArea(left = 0, top = 0, right = 0, bottom = 0)

// The WebView derives `env(safe-area-inset-*)` from these window insets.
internal fun webViewInsets(incoming: WebViewWindowInsets, safeArea: ProductSafeArea): WebViewWindowInsets {
    val none = WindowEdges(left = 0, top = 0, right = 0, bottom = 0)
    return incoming.copy(
        statusBars = none,
        navigationBars = none,
        captionBar = none,
        displayCutout = WindowEdges(safeArea.left, safeArea.top, safeArea.right, safeArea.bottom),
    )
}
