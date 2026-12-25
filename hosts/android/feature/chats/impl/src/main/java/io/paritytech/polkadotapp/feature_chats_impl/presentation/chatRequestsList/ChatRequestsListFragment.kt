package io.paritytech.polkadotapp.feature_chats_impl.presentation.chatRequestsList

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.fragment.app.viewModels
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.common.presentation.tabbar.BottomNavHeightProvider
import io.paritytech.polkadotapp.design.components.navigationbar.LocalAppNavigationBarInsets
import io.paritytech.polkadotapp.feature_chats_impl.presentation.chatRequestsList.compose.ChatRequestsListScreen
import io.paritytech.polkadotapp.feature_chats_impl.presentation.formatter.ChatMessageTimeFormatter
import io.paritytech.polkadotapp.feature_chats_impl.presentation.formatter.LocalChatMessageTimeFormatter
import javax.inject.Inject

@AndroidEntryPoint
class ChatRequestsListFragment : BaseComposeFragment<ChatRequestsListViewModel>() {
    override val viewModel: ChatRequestsListViewModel by viewModels()

    @Inject
    lateinit var chatMessageTimeFormatter: ChatMessageTimeFormatter

    @Inject
    lateinit var bottomNavHeightProvider: BottomNavHeightProvider

    @Composable
    override fun Screen() {
        val bottomNavHeight by bottomNavHeightProvider.heightDp.collectAsStateWithLifecycle()
        CompositionLocalProvider(
            LocalChatMessageTimeFormatter provides chatMessageTimeFormatter,
            LocalAppNavigationBarInsets provides WindowInsets(bottom = bottomNavHeight),
        ) {
            ChatRequestsListScreen(contract = viewModel)
        }
    }
}
