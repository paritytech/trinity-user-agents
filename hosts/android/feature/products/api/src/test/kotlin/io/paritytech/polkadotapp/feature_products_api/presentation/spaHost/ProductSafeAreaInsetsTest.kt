package io.paritytech.polkadotapp.feature_products_api.presentation.spaHost

import io.paritytech.polkadotapp.common.presentation.tabbar.TabBarMode
import org.junit.Assert.assertEquals
import org.junit.Test

class ProductSafeAreaInsetsTest {
    private val noEdges = WindowEdges(left = 0, top = 0, right = 0, bottom = 0)
    private val systemBars = WindowEdges(left = 0, top = 216, right = 0, bottom = 72)
    private val cutout = WindowEdges(left = 0, top = 156, right = 0, bottom = 0)
    private val tabBarRestingHeight = 324

    private val browser = ProductSafeAreaSources(
        systemBars = systemBars,
        cutout = cutout,
        tabBarRestingHeight = tabBarRestingHeight,
        tabBarShown = false,
        tabBarHiddenFraction = 0f,
        overlayTop = 0,
    )

    @Test
    fun bottomIncludesDockletOnlyWhenRestingShown() {
        val screen = Any()
        val modes = listOf(
            TabBarMode.Absent,
            TabBarMode.Main,
            TabBarMode.TuckedOverScreen(screen),
            TabBarMode.TuckedOverScreenIfAutoHideOn(screen),
            TabBarMode.HiddenByScreen(screen),
        )

        val bottoms = modes.map { mode ->
            listOf(0f, 1f).map { hiddenFraction ->
                productSafeArea(browser.copy(tabBarShown = mode.showsBar, tabBarHiddenFraction = hiddenFraction)).bottom
            }
        }

        assertEquals(
            listOf(
                listOf(72, 72),
                listOf(tabBarRestingHeight, 72),
                listOf(tabBarRestingHeight, 72),
                listOf(tabBarRestingHeight, 72),
                listOf(72, 72),
            ),
            bottoms,
        )
    }

    @Test
    fun topIsStatusBarPlusCutoutPlusStripPlusNavBar() {
        val navigationBar = 168
        val tallCutout = cutout.copy(top = 240)

        val tops = listOf(
            productSafeArea(browser),
            productSafeArea(browser.copy(overlayTop = navigationBar)),
            productSafeArea(browser.copy(cutout = tallCutout, overlayTop = navigationBar)),
        ).map { it.top }

        assertEquals(listOf(216, 216 + navigationBar, 240 + navigationBar), tops)
    }

    @Test
    fun sidesAreSystemOnlyAndIgnoreTuckedNub() {
        val landscape = browser.copy(
            systemBars = WindowEdges(left = 0, top = 60, right = 144, bottom = 0),
            cutout = WindowEdges(left = 156, top = 0, right = 0, bottom = 0),
            tabBarShown = true,
            tabBarHiddenFraction = 1f,
        )

        assertEquals(ProductSafeArea(left = 156, top = 60, right = 144, bottom = 0), productSafeArea(landscape))
    }

    @Test
    fun openedCardTopAddsVisibleFaceHeight() {
        val unfoldedFace = 660
        val foldedFace = 180

        val tops = listOf(unfoldedFace, foldedFace).map { productSafeArea(browser.copy(overlayTop = it)).top }

        assertEquals(listOf(216 + unfoldedFace, 216 + foldedFace), tops)
    }

    @Test
    fun hiddenDockletUnderExpandedCardAddsNoBottom() {
        val expandedCard = browser.copy(tabBarShown = TabBarMode.HiddenByScreen(Any()).showsBar, overlayTop = 660)

        assertEquals(72, productSafeArea(expandedCard).bottom)
    }

    @Test
    fun publishesOncePerSettle() {
        val shown = productSafeArea(browser.copy(tabBarShown = true))
        val tucked = productSafeArea(browser.copy(tabBarShown = true, tabBarHiddenFraction = 1f))
        val drag = listOf(0f, 0.2f, 0.5f, 0.9f, 1f, 1f, 0.6f, 0.1f, 0f)

        val published = drag.runningFold<Float, ProductSafeArea?>(null) { held, hiddenFraction ->
            heldProductSafeArea(
                held = held,
                candidate = productSafeArea(browser.copy(tabBarShown = true, tabBarHiddenFraction = hiddenFraction)),
                settled = tabBarSettled(hiddenFraction),
                resumed = true,
            )
        }.filterNotNull().zipWithNext().filter { (before, after) -> before != after }.map { it.second }

        assertEquals(listOf(tucked, shown), published)
    }

    @Test
    fun backPreviewKeepsLastValueWithTopInset() {
        val held = productSafeArea(browser.copy(tabBarShown = true))
        val preview = productSafeArea(browser.copy(tabBarShown = true, systemBars = noEdges, cutout = noEdges))

        val kept = listOf(
            heldProductSafeArea(held = held, candidate = preview, settled = true, resumed = false),
            heldProductSafeArea(held = null, candidate = preview, settled = true, resumed = false),
            heldProductSafeArea(held = held, candidate = preview, settled = true, resumed = true),
            heldProductSafeArea(held = preview, candidate = held, settled = false, resumed = false),
        )

        assertEquals(listOf(held, preview, held, held), kept)
    }

    @Test
    fun imeDoesNotChangeInsets() {
        val safeArea = productSafeArea(browser.copy(tabBarShown = true))
        val keyboards = listOf(noEdges, WindowEdges(left = 0, top = 0, right = 0, bottom = 270))

        val applied = keyboards.map { ime ->
            webViewInsets(
                incoming = WebViewWindowInsets(
                    statusBars = systemBars.copy(bottom = 0),
                    navigationBars = systemBars.copy(top = 0),
                    captionBar = noEdges,
                    displayCutout = cutout,
                    ime = ime,
                ),
                safeArea = safeArea,
            )
        }

        val expectedCutout = WindowEdges(left = 0, top = 216, right = 0, bottom = tabBarRestingHeight)
        assertEquals(
            keyboards.map { ime ->
                WebViewWindowInsets(
                    statusBars = noEdges,
                    navigationBars = noEdges,
                    captionBar = noEdges,
                    displayCutout = expectedCutout,
                    ime = ime,
                )
            },
            applied,
        )
    }
}
