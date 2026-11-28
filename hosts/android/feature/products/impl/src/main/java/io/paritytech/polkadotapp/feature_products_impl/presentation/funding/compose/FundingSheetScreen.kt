package io.paritytech.polkadotapp.feature_products_impl.presentation.funding.compose

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaBottomSheetSurface
import io.paritytech.polkadotapp.design.components.progress.Shimmer
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingScreen
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingSheetViewModel
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.screens.FundingAmountViewModel

private val SKELETON_FIGURE_HEIGHT = 64.dp
private val SKELETON_ROW_HEIGHT = 48.dp
private const val SKELETON_ROWS = 4

@Composable
fun FundingSheetScreen(sheet: FundingSheetViewModel) {
    val entry by sheet.screen.collectAsStateWithLifecycle()

    BackHandler(onBack = sheet::onBack)

    NovaBottomSheetSurface {
        val contentModifier = Modifier
            .fillMaxWidth()
            .padding(PolkadotTheme.spacings.mediumIncreased)

        val current = entry
        val key = "funding-screen-${current?.key}"
        when (current?.screen) {
            null -> FundingSkeleton(modifier = contentModifier)
            FundingScreen.AMOUNT -> {
                val viewModel = hiltViewModel<FundingAmountViewModel, FundingAmountViewModel.Factory>(key = key) { it.create(sheet) }
                val state by viewModel.state.collectAsStateWithLifecycle()
                state?.let {
                    FundingAmountScreen(
                        modifier = contentModifier,
                        state = it,
                        onRailSelected = viewModel::onRailSelected,
                        onKey = viewModel::onKey,
                        onPreset = viewModel::onPreset,
                        onContinue = viewModel::onContinue,
                        onClose = viewModel::onClose,
                    )
                } ?: FundingSkeleton(contentModifier)
            }
        }
    }
}

@Composable
private fun FundingSkeleton(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased),
    ) {
        Shimmer(modifier = Modifier.fillMaxWidth().height(SKELETON_FIGURE_HEIGHT))
        repeat(SKELETON_ROWS) {
            Shimmer(modifier = Modifier.fillMaxWidth().height(SKELETON_ROW_HEIGHT))
        }
    }
}
