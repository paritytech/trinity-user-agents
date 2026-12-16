package io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.tabbar.LocalTabBarHiddenFraction
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonShape
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButton
import io.paritytech.polkadotapp.design.components.button.icon.PolkadotIconButtonSize
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.docklet.rememberDockletGlassButtonStyle
import io.paritytech.polkadotapp.design.components.navigationbar.LocalAppNavigationBarInsets
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_chats_impl.presentation.ChatTestTags
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.ChatListViewModel
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components.ChatListContent
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components.ChatListLoading
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components.IdleSearchEntry
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components.SearchRevealContainer
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.compose.components.icons.StartNewChat
import io.paritytech.polkadotapp.feature_chats_impl.presentation.list.models.ChatListUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.dockletBandPx
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.rememberSearchPullState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.util.visibleDockletBandPx
import kotlinx.collections.immutable.persistentListOf

@Composable
fun ChatListScreen() {
    val viewModel = hiltViewModel<ChatListViewModel>()
    val state by viewModel.state.collectAsStateWithLifecycle()

    ChatListScreenInternal(
        loadingState = state,
        onAddContactClick = viewModel::onAddContactClick,
        onChatClick = viewModel::onChatClick,
        onNewRequestsClick = viewModel::onNewRequestsClick,
        onSearchBarClick = viewModel::onSearchBarClick,
    )
}

@Composable
private fun ChatListScreenInternal(
    loadingState: LoadingState<ChatListUiState>,
    onAddContactClick: () -> Unit,
    onChatClick: (ChatListUiState.ChatItem) -> Unit,
    onNewRequestsClick: () -> Unit,
    onSearchBarClick: () -> Unit,
) {
    val revealState = rememberSearchPullState()
    val density = LocalDensity.current
    var newChatButtonHeight by remember { mutableStateOf(0.dp) }
    val newChatButtonBottomOffset = PolkadotTheme.spacings.mediumIncreased
    val barInsets = LocalAppNavigationBarInsets.current
    val navigationBars = WindowInsets.navigationBars
    val barHiddenFraction = LocalTabBarHiddenFraction.current.collectAsStateWithLifecycle()

    PolkadotSurface {
        Box(modifier = Modifier.fillMaxSize()) {
            when (loadingState) {
                is LoadingState.Loaded -> SearchRevealContainer(
                    state = revealState,
                    onPulledOpen = onSearchBarClick,
                    header = {
                        IdleSearchEntry(
                            isOpening = revealState.isFinishing,
                            onClick = { if (!revealState.isFinishing) onSearchBarClick() },
                        )
                    },
                    content = {
                        ChatListContent(
                            state = loadingState.data,
                            onChatClick = onChatClick,
                            onNewRequestsClick = onNewRequestsClick,
                            bottomClearance = newChatButtonHeight + newChatButtonBottomOffset,
                        )
                    },
                )

                else -> Box(modifier = Modifier.statusBarsPadding()) {
                    ChatListLoading()
                }
            }

            NewChatButton(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .windowInsetsPadding(barInsets)
                    .padding(end = PolkadotTheme.spacings.large, bottom = newChatButtonBottomOffset)
                    .offset {
                        val barInsetBottom = barInsets.getBottom(this)
                        val navigationBarsBottom = navigationBars.getBottom(this)
                        val visibleBand = visibleDockletBandPx(barInsetBottom, navigationBarsBottom, barHiddenFraction.value)
                        IntOffset(0, dockletBandPx(barInsetBottom, navigationBarsBottom) - visibleBand)
                    }
                    .onSizeChanged { newChatButtonHeight = with(density) { it.height.toDp() } }
                    .testTag(ChatTestTags.NEW_CHAT_BUTTON),
                onClick = onAddContactClick,
            )
        }
    }
}

@Composable
private fun NewChatButton(
    modifier: Modifier,
    onClick: () -> Unit,
) {
    DockletGlassTheme {
        PolkadotIconButton(
            icon = StartNewChat,
            onClick = onClick,
            modifier = modifier,
            style = rememberDockletGlassButtonStyle(backdrop = PolkadotTheme.colors.bg.surface.main),
            size = PolkadotIconButtonSize.medium(),
            shape = PolkadotButtonShape.pill,
        )
    }
}

@Preview(backgroundColor = 0xFF000000, showBackground = true)
@Composable
private fun ChatListScreenPreview() {
    PolkadotTheme {
        ChatListScreenInternal(
            loadingState = LoadingState.Loaded(
                ChatListUiState(
                    chats = persistentListOf(),
                    pendingRequestsCount = 1
                )
            ),
            onAddContactClick = {},
            onChatClick = {},
            onNewRequestsClick = {},
            onSearchBarClick = {},
        )
    }
}
