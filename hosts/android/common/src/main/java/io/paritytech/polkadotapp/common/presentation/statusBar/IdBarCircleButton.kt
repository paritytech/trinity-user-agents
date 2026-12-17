package io.paritytech.polkadotapp.common.presentation.statusBar

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.unit.DpSize
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

@Composable
fun IdBarCircleButton(
    modifier: Modifier = Modifier,
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    highlighted: Boolean = false,
) {
    IdBarCircleButton(
        contentDescription = contentDescription,
        onClick = onClick,
        modifier = modifier,
        highlighted = highlighted,
    ) {
        NovaIcon(
            modifier = Modifier.size(IdBarMetrics.GlyphSize),
            imageVector = icon,
            tint = PolkadotTheme.colors.fg.primary,
        )
    }
}

@Composable
fun IdBarCircleButton(
    modifier: Modifier = Modifier,
    contentDescription: String,
    onClick: () -> Unit,
    highlighted: Boolean = false,
    content: @Composable BoxScope.() -> Unit,
) {
    val viewConfiguration = LocalViewConfiguration.current
    val hitAreaConfiguration = remember(viewConfiguration) {
        object : ViewConfiguration by viewConfiguration {
            override val minimumTouchTargetSize = DpSize(IdBarMetrics.HitArea, IdBarMetrics.HitArea)
        }
    }

    CompositionLocalProvider(LocalViewConfiguration provides hitAreaConfiguration) {
        IdBarGlass(
            modifier = modifier,
            contentDescription = contentDescription,
            onClick = onClick,
            highlighted = highlighted,
        ) {
            Box(
                modifier = Modifier.size(IdBarMetrics.ControlSize),
                contentAlignment = Alignment.Center,
                content = content,
            )
        }
    }
}
