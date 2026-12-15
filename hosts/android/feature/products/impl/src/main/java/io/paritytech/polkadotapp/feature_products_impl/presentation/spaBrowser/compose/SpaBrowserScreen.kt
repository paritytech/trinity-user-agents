package io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.compose

import android.webkit.WebView
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.common.presentation.statusBar.StatusBarTitle
import io.paritytech.polkadotapp.common.presentation.tabbar.ShowTabBarTucked
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButton
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButtonSize
import io.paritytech.polkadotapp.design.components.error.DefaultErrorState
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Refreshing
import io.paritytech.polkadotapp.design.components.progress.NovaLinearProgressIndicator
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsLoadProgress
import io.paritytech.polkadotapp.feature_products_api.domain.error.ProductResolutionError
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.ProductSafeArea
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.ProductWebViewHost
import io.paritytech.polkadotapp.feature_products_api.presentation.spaHost.rememberProductSafeArea
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.SpaBrowserPageState
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.SpaBrowserUiState
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.SpaBrowserViewModel
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose.ProductStatusBarTitle
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SpaBrowserScreen(viewModel: SpaBrowserViewModel) {
    ShowTabBarTucked()

    val state by viewModel.state.collectAsStateWithLifecycle()
    val webView by viewModel.webView.collectAsStateWithLifecycle()

    BackHandler {
        viewModel.onBackPressed()
    }

    StatusBarTitle {
        state.statusBar?.let { statusBar ->
            ProductStatusBarTitle(
                state = statusBar,
                onProceedInChatClick = viewModel::onProceedInChatClick,
                onReloadClick = viewModel::onRefresh,
                onShareClick = viewModel::onShareClick,
                onCloseAppClick = viewModel::onCloseAppClick,
            )
        }
    }

    LifecycleStartEffect(Unit) {
        viewModel.onScreenStarted()

        onStopOrDispose { }
    }

    SpaBrowserScreenInternal(
        state = state,
        webView = webView,
        onRefresh = viewModel::onRefresh,
    )
}

@Composable
internal fun SpaBrowserScreenInternal(
    state: SpaBrowserUiState,
    webView: WebView?,
    onRefresh: () -> Unit,
) {
    val safeArea = rememberProductSafeArea(overlayTop = 0, overlaySettled = true)
    val density = LocalDensity.current
    val safeAreaTop = with(density) { safeArea.top.toDp() }
    val safeAreaBottom = with(density) { safeArea.bottom.toDp() }

    PolkadotSurface(color = PolkadotTheme.colors.bg.surface.main) {
        Box(modifier = Modifier.fillMaxSize()) {
            SpaBrowserPageContent(
                pageState = state.pageState,
                webView = webView,
                safeArea = safeArea,
            )

            DotNsLoadProgressBar(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = safeAreaTop)
                    .fillMaxWidth(),
                progress = state.loadProgress,
            )

            if (state.isDevServer) {
                PolkadotIconButton(
                    icon = NovaIcons.Refreshing,
                    onClick = onRefresh,
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(bottom = safeAreaBottom)
                        .padding(PolkadotTheme.spacings.mediumIncreased),
                    style = PolkadotButtonStyle.secondary(),
                    size = PolkadotIconButtonSize.medium(),
                )
            }
        }
    }
}

/**
 * Thin progress bar shown under the top bar while the `.dot` content loads. The phases map onto
 * fixed regions of the bar so it only ever fills forward:
 * - **Resolving** animates `0 → [RESOLVE_BAND_END]` over [BAND_ANIM_MILLIS]ms,
 * - **Downloading** tracks bytes across the middle band `[RESOLVE_BAND_END, DOWNLOAD_BAND_END]`,
 * - **Unpacking** animates `[DOWNLOAD_BAND_END] → 1` over [BAND_ANIM_MILLIS]ms.
 *
 * Hidden when idle / completed / failed.
 */
@Composable
private fun DotNsLoadProgressBar(
    modifier: Modifier = Modifier,
    progress: DotNsLoadProgress,
) {
    val target = when (progress) {
        DotNsLoadProgress.Resolving -> RESOLVE_BAND_END
        is DotNsLoadProgress.Downloading ->
            progress.fraction?.let { RESOLVE_BAND_END + (DOWNLOAD_BAND_END - RESOLVE_BAND_END) * it } ?: RESOLVE_BAND_END
        DotNsLoadProgress.Unpacking -> 1f
        DotNsLoadProgress.Idle, DotNsLoadProgress.Completed, is DotNsLoadProgress.Failed -> 0f
    }

    val animationSpec: AnimationSpec<Float> = if (progress is DotNsLoadProgress.Downloading) {
        spring(stiffness = Spring.StiffnessLow)
    } else {
        tween(BAND_ANIM_MILLIS)
    }

    val animatedFraction by animateFloatAsState(
        targetValue = target,
        animationSpec = animationSpec,
        label = "dotNsLoadFraction",
    )

    val isLoading = progress is DotNsLoadProgress.Resolving ||
        progress is DotNsLoadProgress.Downloading ||
        progress is DotNsLoadProgress.Unpacking

    if (isLoading) {
        NovaLinearProgressIndicator(
            progress = animatedFraction,
            modifier = modifier,
            color = PolkadotTheme.colors.fg.link
        )
    }
}

@Composable
private fun SpaBrowserPageContent(
    pageState: SpaBrowserPageState,
    webView: WebView?,
    safeArea: ProductSafeArea,
) {
    when (pageState) {
        SpaBrowserPageState.Content -> ProductWebViewHost(
            modifier = Modifier.fillMaxSize(),
            webView = webView,
            safeArea = safeArea,
        )

        SpaBrowserPageState.NoAppSurface -> DefaultErrorState(
            text = stringResource(RCommon.string.spa_browser_page_no_app_surface),
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
                .background(PolkadotTheme.colors.bg.surface.container),
        )

        is SpaBrowserPageState.Failed -> DefaultErrorState(
            text = stringResource(pageState.error.userMessage()),
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
                .background(PolkadotTheme.colors.bg.surface.container),
        )
    }
}

private const val RESOLVE_BAND_END = 0.1f
private const val DOWNLOAD_BAND_END = 0.9f
private const val BAND_ANIM_MILLIS = 300

@StringRes
private fun ProductResolutionError.userMessage(): Int = when (this) {
    ProductResolutionError.MalformedManifest -> RCommon.string.product_resolution_error_malformed_manifest
    ProductResolutionError.Unknown -> RCommon.string.product_resolution_error_unknown
}

@Preview
@Composable
private fun SpaBrowserScreenPreview() {
    PolkadotTheme {
        SpaBrowserScreenInternal(
            state = SpaBrowserUiState(
                loadProgress = DotNsLoadProgress.Downloading(0.4f),
            ),
            webView = null,
            onRefresh = {},
        )
    }
}
