package io.paritytech.polkadotapp.tools_media_connection_impl

import io.paritytech.polkadotapp.tools_media_connection_api.domain.CallAudioOwnership
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
internal class RealCallAudioOwnership @Inject constructor() : CallAudioOwnership {
    private val productCalls = mutableMapOf<Any, () -> Unit>()
    private var chatCallActive = false

    override fun startChatCall() {
        chatCallActive = true
        val ending = productCalls.values.toList()
        productCalls.clear()
        ending.forEach { endCall -> endCall() }
    }

    override fun endChatCall() {
        chatCallActive = false
    }

    override fun startProductCall(call: Any, endCall: () -> Unit): Boolean {
        if (chatCallActive) return false
        productCalls[call] = endCall
        return true
    }

    override fun endProductCall(call: Any) {
        productCalls.remove(call)
    }
}
