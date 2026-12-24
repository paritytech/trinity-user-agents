package io.paritytech.polkadotapp.design.components.idBar

import android.animation.ValueAnimator
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.docklet.DockletGeometry
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.docklet.LocalDockletPalette
import io.paritytech.polkadotapp.design.components.dropdown.NovaDropdownMenu
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

@Composable
fun IdBarMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    width: Dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    val menuTop = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() +
        IdBarMetrics.BarHeight + IdBarMetrics.MenuGapUnderBar
    val maxHeight = LocalWindowInfo.current.containerDpSize.height -
        menuTop -
        WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() -
        DockletGeometry.DockHeight -
        IdBarMetrics.MenuBottomClearance

    DockletGlassTheme {
        val glass = LocalDockletPalette.current

        NovaDropdownMenu(
            modifier = Modifier.width(width),
            expanded = expanded,
            onDismissRequest = onDismissRequest,
            offset = IdBarMetrics.menuOffset,
            shape = PolkadotTheme.shapes.extraLarge,
            color = glass.glassFill,
            border = BorderStroke(PolkadotTheme.borders.default, glass.glassStroke),
            motion = IdBarMotion.menuMotion(ValueAnimator.areAnimatorsEnabled()),
        ) {
            Column(
                modifier = Modifier
                    .heightIn(max = maxHeight.coerceAtLeast(0.dp))
                    .verticalScroll(rememberScrollState()),
                content = content,
            )
        }
    }
}
