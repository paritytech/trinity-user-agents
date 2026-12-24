package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import io.paritytech.polkadotapp.common.domain.model.DataByteArray

sealed interface ProductBotMessage {
    /** [alt] is the product's one-line description, shown where the message is listed rather than drawn. */
    data class Custom(val messageType: String, val data: DataByteArray, val alt: String? = null) : ProductBotMessage

    data class Text(val text: String) : ProductBotMessage
}
