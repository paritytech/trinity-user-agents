package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_media_connection_impl.AudioCaptureState
import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Test
import org.webrtc.MediaStreamTrack
import uniffi.truapi.MediaTrackState

class NativeMediaCaptureTest {
    private val captureState = MutableStateFlow(AudioCaptureState.IDLE)
    private val core = mockk<WebRtcCore> {
        every { audioCaptureState } returns captureState
        every { forgetFailedAudioCapture() } answers { callOriginal() }
        every { peerConnectionFactory.createAudioSource(any()) } returns mockk(relaxed = true)
        every { peerConnectionFactory.createAudioTrack(any(), any()) } returns mockk(relaxed = true) {
            every { state() } returns MediaStreamTrack.State.LIVE
            every { enabled() } returns false
        }
    }

    // Every call shares the recorder, and its failure stays set after the call that met it is over.
    @Test
    fun `a microphone that failed in an earlier call starts clean in the next one`() {
        captureState.value = AudioCaptureState.FAILED

        assertEquals(MediaTrackState.STARTING, microphoneState())
    }

    @Test
    fun `a microphone another call is recording keeps its state`() {
        captureState.value = AudioCaptureState.LIVE

        microphoneState()

        assertEquals(AudioCaptureState.LIVE, captureState.value)
    }

    private fun microphoneState(): MediaTrackState {
        val capture = NativeMediaCapture(mockk(relaxed = true), core)
        capture.microphone()
        return capture.state(null).microphone
    }
}
