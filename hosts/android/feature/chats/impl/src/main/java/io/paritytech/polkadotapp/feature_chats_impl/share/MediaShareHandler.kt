package io.paritytech.polkadotapp.feature_chats_impl.share

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_impl.ChatsRouter
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.MediaShareError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.ShareToChatPayload
import javax.inject.Inject

class MediaShareHandler @Inject constructor(
    private val chatsRouter: ChatsRouter,
) {
    fun handle(payload: ShareToChatPayload): Result<Unit> {
        if (payload.sources.isEmpty()) return Result.failure(MediaShareError.NothingToShare)

        return runCancellableCatching { chatsRouter.openShareToChat(payload) }
    }
}
