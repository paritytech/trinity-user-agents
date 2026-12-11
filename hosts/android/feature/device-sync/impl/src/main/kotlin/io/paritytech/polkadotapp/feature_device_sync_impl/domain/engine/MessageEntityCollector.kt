package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase
import javax.inject.Inject
import kotlin.time.Instant

class MessageEntityCollector @Inject constructor(
    private val applyRemoteChatMessageUseCase: ApplyRemoteChatMessageUseCase,
) : SyncEntityCollector {
    override suspend fun collect(checkpoint: Instant): List<SyncEntity> {
        val messages = applyRemoteChatMessageUseCase.getMessagesUpdatedAfter(checkpoint)
        return listOfNotNull(messages.takeIf { it.isNotEmpty() }?.let(SyncEntity::Messages))
    }
}
