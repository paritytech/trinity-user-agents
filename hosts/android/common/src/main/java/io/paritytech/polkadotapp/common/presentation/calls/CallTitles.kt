package io.paritytech.polkadotapp.common.presentation.calls

import androidx.annotation.StringRes
import io.paritytech.polkadotapp.common.R

@StringRes
fun ringingCallTitleRes(isOutgoing: Boolean, isVideo: Boolean): Int = when {
    isOutgoing && isVideo -> R.string.chat_message_call_outgoing_video
    isOutgoing -> R.string.chat_message_call_outgoing_voice
    isVideo -> R.string.chat_message_call_incoming_video
    else -> R.string.chat_message_call_incoming_voice
}
