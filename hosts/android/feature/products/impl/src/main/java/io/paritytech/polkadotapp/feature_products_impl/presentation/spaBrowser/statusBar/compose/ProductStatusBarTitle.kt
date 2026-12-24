package io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.common.presentation.statusBar.IdBarPill
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.PolkadotMark
import io.paritytech.polkadotapp.design.components.idBar.IdBarMenu
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.ProductMenu
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.ProductStatusBarUiState
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose.components.icons.ChatBubbleOvalLeft
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose.components.icons.ExternalLink
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose.components.icons.RotateCw
import io.paritytech.polkadotapp.feature_products_impl.presentation.spaBrowser.statusBar.compose.components.icons.XMark
import io.paritytech.polkadotapp.common.R as RCommon

private val MenuIconSize = 20.dp

@Composable
fun ProductStatusBarTitle(
    state: ProductStatusBarUiState,
    onProceedInChatClick: () -> Unit,
    onReloadClick: () -> Unit,
    onShareClick: () -> Unit,
    onCloseAppClick: () -> Unit,
) {
    var menuExpanded by remember { mutableStateOf(false) }

    fun select(action: () -> Unit) {
        menuExpanded = false
        action()
    }

    val screenWidth = LocalWindowInfo.current.containerDpSize.width

    Box {
        IdBarPill(
            modifier = Modifier.widthIn(max = IdBarMetrics.pillMaxWidth(screenWidth, trailingButtons = 0, hasBack = false)),
            title = state.title,
            contentDescription = stringResource(RCommon.string.id_bar_product_menu, state.title),
            onClick = { menuExpanded = !menuExpanded },
            highlighted = menuExpanded,
            leading = { ProductLogo() },
        )

        IdBarMenu(
            expanded = menuExpanded,
            onDismissRequest = { menuExpanded = false },
            width = IdBarMetrics.ProductMenuWidth,
        ) {
            Column(modifier = Modifier.padding(PolkadotTheme.spacings.small)) {
                val menu = state.menu

                if (menu is ProductMenu.Product && menu.servesChat) {
                    ProductMenuOption(
                        text = stringResource(RCommon.string.spa_browser_menu_proceed_in_chat),
                        icon = ChatBubbleOvalLeft,
                        onClick = { select(onProceedInChatClick) },
                    )
                }

                ProductMenuOption(
                    text = stringResource(RCommon.string.spa_browser_menu_reload),
                    icon = RotateCw,
                    onClick = { select(onReloadClick) },
                )

                if (menu is ProductMenu.Product) {
                    ProductMenuOption(
                        text = stringResource(RCommon.string.spa_browser_menu_share),
                        icon = ExternalLink,
                        onClick = { select(onShareClick) },
                    )
                }

                HorizontalDivider(
                    modifier = Modifier.padding(
                        horizontal = PolkadotTheme.spacings.small,
                        vertical = PolkadotTheme.spacings.smallIncreased,
                    ),
                    color = PolkadotTheme.colors.stroke.primary,
                )

                ProductMenuOption(
                    text = stringResource(RCommon.string.spa_browser_menu_close_app),
                    icon = XMark,
                    onClick = { select(onCloseAppClick) },
                )
            }
        }
    }
}

@Composable
private fun ProductLogo() {
    PolkadotSurface(
        modifier = Modifier.size(IdBarMetrics.IconCircle),
        shape = CircleShape,
        color = PolkadotTheme.colors.fg.primary.copy(alpha = IdBarMetrics.IconCircleAlpha),
    ) {
        Box(contentAlignment = Alignment.Center) {
            NovaIcon(
                modifier = Modifier.size(IdBarMetrics.LogoSize),
                imageVector = NovaIcons.PolkadotMark,
                tint = PolkadotTheme.colors.fg.primary,
            )
        }
    }
}

@Composable
private fun ProductMenuOption(
    text: String,
    icon: ImageVector,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = IdBarMetrics.MenuRowHeight)
            .clickable(onClick = onClick)
            .padding(
                start = PolkadotTheme.spacings.extraMedium,
                end = PolkadotTheme.spacings.small,
                top = PolkadotTheme.spacings.small,
                bottom = PolkadotTheme.spacings.small,
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraMedium),
    ) {
        NovaIcon(
            modifier = Modifier.size(MenuIconSize),
            imageVector = icon,
            tint = PolkadotTheme.colors.fg.primary,
        )

        NovaText(
            text = text,
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.primary,
        )
    }
}

@Preview(backgroundColor = 0xFF000000, showBackground = true)
@Composable
private fun ProductStatusBarTitlePreview() {
    PolkadotTheme {
        DockletGlassTheme {
            ProductStatusBarTitle(
                state = ProductStatusBarUiState(title = "Coin Flip", menu = ProductMenu.WebPage),
                onProceedInChatClick = {},
                onReloadClick = {},
                onShareClick = {},
                onCloseAppClick = {},
            )
        }
    }
}
