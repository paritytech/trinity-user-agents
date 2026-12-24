package io.paritytech.polkadotapp.design.components.topbar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.fastForEach
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonShape
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButton
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButtonSize
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.idBar.IdBarCircleButton
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.persistentListOf

const val MAX_TOP_BAR_ACTIONS = 3

private val LeadingContentSize = 40.dp

private val TopBarHeight = 64.dp

enum class TopBarTitleAlignment { Start, Center }

enum class TopBarTitleSize { Standard, Medium, Large }

@Composable
fun PolkadotTopBar(
    modifier: Modifier = Modifier,
    navigationAction: TopBarAction? = null,
    title: String? = null,
    subtitle: String? = null,
    titleAlignment: TopBarTitleAlignment = TopBarTitleAlignment.Start,
    titleSize: TopBarTitleSize = TopBarTitleSize.Standard,
    actions: ImmutableList<TopBarAction> = persistentListOf(),
    leadingContent: (@Composable () -> Unit)? = null,
    titleTrailingContent: (@Composable () -> Unit)? = null,
    content: (@Composable () -> Unit)? = null,
) {
    TopBar(
        modifier = modifier,
        navigationAction = navigationAction,
        title = remember(title) { title?.let(::AnnotatedString) },
        subtitle = subtitle,
        titleAlignment = titleAlignment,
        titleSize = titleSize,
        actions = actions,
        leadingContent = leadingContent,
        titleTrailingContent = titleTrailingContent,
        content = content,
    )
}

@Composable
fun PolkadotTopBar(
    modifier: Modifier = Modifier,
    navigationAction: TopBarAction? = null,
    title: AnnotatedString,
    subtitle: String? = null,
    titleAlignment: TopBarTitleAlignment = TopBarTitleAlignment.Start,
    titleSize: TopBarTitleSize = TopBarTitleSize.Standard,
    actions: ImmutableList<TopBarAction> = persistentListOf(),
    leadingContent: (@Composable () -> Unit)? = null,
    titleTrailingContent: (@Composable () -> Unit)? = null,
    content: (@Composable () -> Unit)? = null,
) {
    TopBar(
        modifier = modifier,
        navigationAction = navigationAction,
        title = title,
        subtitle = subtitle,
        titleAlignment = titleAlignment,
        titleSize = titleSize,
        actions = actions,
        leadingContent = leadingContent,
        titleTrailingContent = titleTrailingContent,
        content = content,
    )
}

@Composable
private fun TopBar(
    modifier: Modifier,
    navigationAction: TopBarAction?,
    title: AnnotatedString?,
    subtitle: String?,
    titleAlignment: TopBarTitleAlignment,
    titleSize: TopBarTitleSize,
    actions: ImmutableList<TopBarAction>,
    leadingContent: (@Composable () -> Unit)?,
    titleTrailingContent: (@Composable () -> Unit)?,
    content: (@Composable () -> Unit)?,
) {
    require(actions.size <= MAX_TOP_BAR_ACTIONS) { "Top bar supports at most $MAX_TOP_BAR_ACTIONS actions" }

    val titleStyle = when (titleSize) {
        TopBarTitleSize.Standard -> PolkadotTheme.typography.title.medium
        TopBarTitleSize.Medium -> PolkadotTheme.typography.title.large
        TopBarTitleSize.Large -> PolkadotTheme.typography.headline.small
    }
    val edgePadding = if (content != null) PolkadotTheme.spacings.mediumIncreased else PolkadotTheme.spacings.tiny
    val innerModifier = Modifier
        .statusBarsPadding()
        .fillMaxWidth()
        .heightIn(min = TopBarHeight)
        .padding(
            start = when {
                content != null -> edgePadding
                navigationAction != null -> IdBarMetrics.SideMargin
                leadingContent != null -> edgePadding
                else -> PolkadotTheme.spacings.mediumIncreased
            },
            end = edgePadding,
            top = PolkadotTheme.spacings.small,
            bottom = PolkadotTheme.spacings.small,
        )

    Box(modifier = modifier) {
        if (content == null && titleAlignment == TopBarTitleAlignment.Center) {
            CenteredTopBar(
                modifier = innerModifier,
                navigationAction = navigationAction,
                leadingContent = leadingContent,
                title = title,
                subtitle = subtitle,
                titleStyle = titleStyle,
                titleTrailingContent = titleTrailingContent,
                actions = actions,
            )
        } else {
            StartTopBar(
                modifier = innerModifier,
                navigationAction = navigationAction,
                leadingContent = leadingContent,
                title = title,
                subtitle = subtitle,
                titleStyle = titleStyle,
                titleTrailingContent = titleTrailingContent,
                actions = actions,
                content = content,
            )
        }
    }
}

@Composable
private fun CenteredTopBar(
    navigationAction: TopBarAction?,
    leadingContent: (@Composable () -> Unit)?,
    title: AnnotatedString?,
    subtitle: String?,
    titleStyle: TextStyle,
    titleTrailingContent: (@Composable () -> Unit)?,
    actions: ImmutableList<TopBarAction>,
    modifier: Modifier = Modifier,
) {
    // Reserve equal side gutters (= the wider side) so the title is centered to the bar itself,
    // not to the leftover gap between an asymmetric leading/trailing (e.g. back + 2 actions).
    Layout(
        modifier = modifier,
        contents = listOf(
            { LeadingGroup(navigationAction, leadingContent) },
            {
                TitleColumn(
                    title = title,
                    subtitle = subtitle,
                    titleStyle = titleStyle,
                    titleTrailingContent = titleTrailingContent,
                    textAlign = TextAlign.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                )
            },
            { if (actions.isNotEmpty()) TopBarActions(actions) },
        ),
    ) { (startMeasurables, centerMeasurables, endMeasurables), constraints ->
        val looseConstraints = constraints.copy(minWidth = 0)
        val start = startMeasurables.map { it.measure(looseConstraints) }
        val end = endMeasurables.map { it.measure(looseConstraints) }

        val sideWidth = maxOf(start.maxOfOrNull { it.width } ?: 0, end.maxOfOrNull { it.width } ?: 0)
        val centerMaxWidth = (constraints.maxWidth - sideWidth * 2).coerceAtLeast(0)
        val center = centerMeasurables.map {
            it.measure(Constraints(maxWidth = centerMaxWidth, maxHeight = constraints.maxHeight))
        }

        val height = maxOf(
            start.maxOfOrNull { it.height } ?: 0,
            end.maxOfOrNull { it.height } ?: 0,
            center.maxOfOrNull { it.height } ?: 0,
            constraints.minHeight,
        )
        layout(constraints.maxWidth, height) {
            start.forEach { it.placeRelative(0, (height - it.height) / 2) }
            end.forEach { it.placeRelative(constraints.maxWidth - it.width, (height - it.height) / 2) }

            val centerTotalWidth = center.sumOf { it.width }
            var centerX = (constraints.maxWidth - centerTotalWidth) / 2
            center.forEach {
                it.placeRelative(centerX, (height - it.height) / 2)
                centerX += it.width
            }
        }
    }
}

@Composable
private fun StartTopBar(
    navigationAction: TopBarAction?,
    leadingContent: (@Composable () -> Unit)?,
    title: AnnotatedString?,
    subtitle: String?,
    titleStyle: TextStyle,
    titleTrailingContent: (@Composable () -> Unit)?,
    actions: ImmutableList<TopBarAction>,
    content: (@Composable () -> Unit)?,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.mediumIncreased),
    ) {
        if (navigationAction != null || leadingContent != null) {
            LeadingGroup(navigationAction, leadingContent)
        }

        // The fill slot (e.g. a search field) takes the flexible middle; the bar owns the weight
        // so callers never deal with RowScope.
        if (content != null) {
            Box(modifier = Modifier.weight(1f)) {
                content()
            }
        } else {
            TitleColumn(
                modifier = Modifier.weight(1f),
                title = title,
                subtitle = subtitle,
                titleStyle = titleStyle,
                titleTrailingContent = titleTrailingContent,
                textAlign = TextAlign.Start,
                horizontalAlignment = Alignment.Start,
            )
        }

        if (actions.isNotEmpty()) {
            TopBarActions(actions)
        }
    }
}

@Composable
private fun LeadingGroup(
    navigationAction: TopBarAction?,
    leadingContent: (@Composable () -> Unit)?,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.small),
    ) {
        if (navigationAction != null) {
            DockletGlassTheme {
                IdBarCircleButton(
                    contentDescription = null,
                    onClick = navigationAction.action,
                ) {
                    NovaIcon(
                        modifier = Modifier.size(IdBarMetrics.GlyphSize),
                        imageVector = navigationAction.icon,
                        tint = PolkadotTheme.colors.fg.primary,
                    )
                }
            }
        }

        if (leadingContent != null) {
            Box(
                modifier = Modifier.size(LeadingContentSize),
                contentAlignment = Alignment.Center,
            ) {
                leadingContent()
            }
        }
    }
}

@Composable
private fun TitleRow(
    title: AnnotatedString,
    titleStyle: TextStyle,
    textAlign: TextAlign,
    trailingContent: (@Composable () -> Unit)?,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.tiny),
    ) {
        NovaText(
            modifier = Modifier.weight(1f, fill = false),
            text = title,
            style = titleStyle,
            color = PolkadotTheme.colors.fg.primary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = textAlign,
        )
        trailingContent?.invoke()
    }
}

@Composable
private fun TitleColumn(
    title: AnnotatedString?,
    subtitle: String?,
    titleStyle: TextStyle,
    titleTrailingContent: (@Composable () -> Unit)?,
    textAlign: TextAlign,
    horizontalAlignment: Alignment.Horizontal,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier,
        horizontalAlignment = horizontalAlignment,
    ) {
        if (title != null) {
            TitleRow(title, titleStyle, textAlign, titleTrailingContent)
        }
        if (subtitle != null) {
            NovaText(
                text = subtitle,
                style = PolkadotTheme.typography.body.small,
                color = PolkadotTheme.colors.fg.tertiary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = textAlign,
            )
        }
    }
}

@Composable
private fun TopBarActions(actions: ImmutableList<TopBarAction>) {
    // Single Row so the parent's itemSpacing never separates individual action buttons —
    // Figma keeps trailing icon buttons flush (their 12dp internal padding is the only gap).
    Row(verticalAlignment = Alignment.CenterVertically) {
        actions.fastForEach { action ->
            TopBarActionButton(
                icon = action.icon,
                onClick = action.action,
            )
        }
    }
}

@Composable
private fun TopBarActionButton(
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    PolkadotIconButton(
        modifier = modifier,
        icon = icon,
        onClick = onClick,
        style = PolkadotButtonStyle.ghost(),
        size = PolkadotIconButtonSize.mediumIncreased(),
        shape = PolkadotButtonShape.pill,
    )
}
