package io.paritytech.polkadotapp.feature_calls_impl.media

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.mockk.verifyOrder
import io.paritytech.polkadotapp.tools_media_connection_api.domain.CallAudioOwnership
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.emptyFlow
import org.junit.Test

class CallAudioRouteControllerTest {
    private val audioManager = mockk<CallAudioManager>(relaxUnitFun = true) {
        every { observeAudioDevices() } returns emptyFlow()
    }
    private val ownership = mockk<CallAudioOwnership>(relaxUnitFun = true)
    private val controller = CallAudioRouteController(audioManager, ownership)

    // A product call puts the audio mode back as it ends, which must not undo the mode of the chat call.
    @Test
    fun `a chat call takes the audio over before it changes the mode`() {
        with(CoroutineScope(Dispatchers.Unconfined)) { controller.start(defaultToSpeaker = false) }

        verifyOrder {
            ownership.startChatCall()
            audioManager.enableCallMode()
        }
    }

    @Test
    fun `a chat call hands the audio back once`() {
        with(CoroutineScope(Dispatchers.Unconfined)) { controller.start(defaultToSpeaker = false) }

        controller.stop()
        controller.stop()

        verify(exactly = 1) { audioManager.disableCallMode() }
        verify(exactly = 1) { ownership.endChatCall() }
    }

    // The service stops the audio when a ringing call is declined, and a product call may be using it.
    @Test
    fun `a declined call leaves the audio alone`() {
        controller.stop()

        verify(exactly = 0) { audioManager.disableCallMode() }
    }
}
