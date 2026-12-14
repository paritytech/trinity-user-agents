package io.paritytech.polkadotapp.feature_chats_api.domain.productRoom

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import uniffi.truapi.chatProductMessageId

/**
 * The store gives each message one id across all chats, but a product picks the id of a message in one
 * room only. The core's chat room rules say under which id the store keeps a message that a product pushes,
 * from the text form of the chat id of its room.
 */
object ProductMessageIds {
    /** The text form of the chat id that the core's chat room rules take as `chat_key`. */
    fun chatKey(chatId: ChatId): String = chatId.value.value.decodeToString()

    /** The id under which the product knows a stored message. */
    fun product(storedId: ChatMessageId, chatId: ChatId): String = chatProductMessageId(chatKey(chatId), storedId)
}
