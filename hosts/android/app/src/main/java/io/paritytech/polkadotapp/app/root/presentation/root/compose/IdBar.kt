package io.paritytech.polkadotapp.app.root.presentation.root.compose

import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarPlateBackground
import io.paritytech.polkadotapp.common.presentation.statusBar.LocalIdBarPlateBackground
import io.paritytech.polkadotapp.common.presentation.statusBar.StatusBarScrollState
import io.paritytech.polkadotapp.design.components.docklet.DockletBackdrop
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.docklet.dockletBackdrop
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletBackdrop
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.theme.PageUnderStatusBarEffect
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

private val ScrimBlurSigma = 2.dp

@Composable
fun IdBar(
    scroll: StatusBarScrollState,
    backdropSource: View,
    showsScrim: Boolean,
    bar: @Composable () -> Unit,
) {
    val backdrop = rememberDockletBackdrop(backdropSource)
    val pageTone = rememberPageTone(backdropSource)
    PageUnderStatusBarEffect(pageTone?.dark)

    Box {
        if (showsScrim) {
            IdBarScrim(
                colour = pageTone?.colour ?: PolkadotTheme.colors.bg.surface.main,
                backdrop = backdrop,
                blurred = scroll.contentUnderBar,
            )
        }

        DockletGlassTheme {
            CompositionLocalProvider(LocalIdBarPlateBackground provides IdBarPlateBackground(backdrop = backdrop)) {
                Box(modifier = Modifier.padding(bottom = PolkadotTheme.spacings.extraTiny)) {
                    bar()
                }
            }
        }
    }
}

@Composable
private fun IdBarScrim(colour: Color, backdrop: DockletBackdrop?, blurred: Boolean) {
    val brush = remember(colour) {
        Brush.verticalGradient(
            0f to colour.copy(alpha = IdBarMetrics.scrimAlphaAt(0.dp)),
            1f to colour.copy(alpha = IdBarMetrics.scrimAlphaAt(IdBarMetrics.ScrimHeight)),
        )
    }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .dockletBackdrop(backdrop, RectangleShape) { if (blurred) ScrimBlurSigma else 0.dp }
            .background(brush)
            .statusBarsPadding()
            .height(IdBarMetrics.ScrimHeight)
    )
}
