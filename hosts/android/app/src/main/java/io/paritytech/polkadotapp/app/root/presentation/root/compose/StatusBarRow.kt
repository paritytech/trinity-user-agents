package io.paritytech.polkadotapp.app.root.presentation.root.compose

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics

/**
 * Transparent, overlaid at the very top like the system status indicators. [title] takes the
 * width [indicators] leave, so a long title ends before them.
 */
@Composable
fun StatusBarRow(
    title: @Composable () -> Unit,
    indicators: @Composable () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .height(IdBarMetrics.BarHeight)
            .padding(horizontal = IdBarMetrics.SideMargin),
        horizontalArrangement = Arrangement.spacedBy(IdBarMetrics.Gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier.weight(1f),
            contentAlignment = Alignment.CenterStart,
        ) {
            title()
        }

        indicators()
    }
}
