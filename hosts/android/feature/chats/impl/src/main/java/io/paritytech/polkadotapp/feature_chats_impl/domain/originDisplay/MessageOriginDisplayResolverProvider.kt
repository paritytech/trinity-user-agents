package io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay

import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.getAccountByIdOrThrow
import io.paritytech.polkadotapp.feature_chats_api.domain.model.OpenChatRequest
import io.paritytech.polkadotapp.feature_chats_impl.domain.ChatEngine
import io.paritytech.polkadotapp.feature_chats_impl.domain.chatDisplay.ChatDisplayGenerator
import javax.inject.Inject

class MessageOriginDisplayResolverProvider @Inject internal constructor(
    private val chatEngine: ChatEngine,
    private val chatDisplayGenerator: ChatDisplayGenerator,
    private val dmChatMessageOriginDisplayResolver: DmChatMessageOriginDisplayResolver.Factory,
    private val accountRepository: AccountRepository
) {
    suspend fun getResolver(request: OpenChatRequest): MessageOriginDisplayResolver {
        return when (request) {
            is OpenChatRequest.ExistingChat -> chatEngine.originDisplayResolver(request.chatId)

            is OpenChatRequest.StartChatWithContact -> dmChatMessageOriginDisplayResolver.create(
                chatDisplay = chatDisplayGenerator.generateAccountChatDisplay(
                    accountId = request.contactAccountId,
                    username = request.username?.getDisplayUsername(),
                    avatarUrl = request.avatar
                ),
                ourAccountId = accountRepository.getAccountByIdOrThrow(request.ourMetaAccountId)
                    .defaultAccountId()
            )
        }
    }
}
