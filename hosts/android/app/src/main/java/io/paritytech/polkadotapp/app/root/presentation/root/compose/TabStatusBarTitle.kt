package io.paritytech.polkadotapp.app.root.presentation.root.compose

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import io.paritytech.polkadotapp.app.root.presentation.main.compose.title
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarPill
import io.paritytech.polkadotapp.common.presentation.tabs.BottomTab
import io.paritytech.polkadotapp.design.components.idBar.IdBarMotion

@Composable
fun TabStatusBarTitle(tab: BottomTab) {
    Crossfade(targetState = tab, animationSpec = tween(IdBarMotion.BAR_FADE_MILLIS), label = "tabStatusBarTitle") { shownTab ->
        IdBarPill(title = shownTab.title(), contentDescription = shownTab.title(), onClick = null)
    }
}
