package io.paritytech.polkadotapp.common.presentation.statusBar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import io.paritytech.polkadotapp.design.components.idBar.IdBarGlass
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

@Composable
fun IdBarPill(
    modifier: Modifier = Modifier,
    title: String,
    contentDescription: String,
    onClick: (() -> Unit)?,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    highlighted: Boolean = false,
) {
    IdBarGlass(
        modifier = modifier,
        contentDescription = contentDescription,
        onClick = onClick,
        highlighted = highlighted,
    ) {
        Row(
            modifier = Modifier
                .height(IdBarMetrics.ControlSize)
                .padding(
                    start = if (leading != null) PolkadotTheme.spacings.tiny else PolkadotTheme.spacings.mediumIncreased,
                    end = PolkadotTheme.spacings.mediumIncreased,
                ),
            horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (leading != null) {
                Row(modifier = Modifier.clearAndSetSemantics {}) { leading() }
            }

            NovaText(
                modifier = Modifier
                    .weight(1f, fill = false)
                    .clearAndSetSemantics {},
                text = title,
                style = PolkadotTheme.typography.title.small,
                color = PolkadotTheme.colors.fg.primary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            trailing?.invoke()
        }
    }
}
