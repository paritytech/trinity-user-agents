package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import java.util.UUID

private val SESSION_ID_PATTERN = Regex("[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}")

@JvmInline
value class ShareSessionId(val value: String) {
    val isWellFormed: Boolean
        get() = SESSION_ID_PATTERN.matches(value)

    companion object {
        fun new(): ShareSessionId = ShareSessionId(UUID.randomUUID().toString())
    }
}
