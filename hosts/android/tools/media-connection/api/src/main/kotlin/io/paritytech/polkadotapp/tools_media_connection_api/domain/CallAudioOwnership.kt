package io.paritytech.polkadotapp.tools_media_connection_api.domain

/**
 * Decides which call holds the call audio of the device. A chat call always wins over the calls of products, and
 * neither side may touch the audio mode or route while the other one holds it.
 *
 * Confined to the main thread.
 */
interface CallAudioOwnership {
    /** Ends every product call before it returns, and refuses new ones until [endChatCall]. */
    fun startChatCall()

    fun endChatCall()

    /**
     * Returns false while a chat call holds the audio.
     *
     * [endCall] runs when a chat call takes the audio over, and has to release the audio before it returns.
     */
    fun startProductCall(call: Any, endCall: () -> Unit): Boolean

    fun endProductCall(call: Any)
}
