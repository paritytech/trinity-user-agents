package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat

import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeFragment
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.compose.ShareToChatScreen

@AndroidEntryPoint
internal class ShareToChatFragment : BaseComposeFragment<ShareToChatViewModel>() {
    override val viewModel: ShareToChatViewModel by viewModels()

    @Composable
    override fun Screen() {
        ShareToChatScreen(contract = viewModel)
    }
}
