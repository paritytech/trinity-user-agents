package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.ArrowLeft

@Composable
fun IdBarBackButton(
    modifier: Modifier = Modifier,
    contentDescription: String,
    onClick: () -> Unit,
) {
    DockletGlassTheme {
        IdBarCircleButton(
            modifier = modifier,
            icon = NovaIcons.ArrowLeft,
            contentDescription = contentDescription,
            onClick = onClick,
        )
    }
}
