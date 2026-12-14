package io.paritytech.polkadotapp.feature_chats_api.domain.extension

import io.paritytech.polkadotapp.common.utils.Identifiable
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import uniffi.truapi.ChatPreviewMessage

abstract class ExternalExtension : ChatExtension, Identifiable {
    override val identifier: String get() = id

    abstract suspend fun dispose()

    /** The message that the chat list row of a room of this extension draws for a message of its preview. */
    open fun productRoomMessage(message: ChatPreviewMessage): ProductRoomMessage? = null
}
