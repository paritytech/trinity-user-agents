package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.AppOpsManager
import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioManager
import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.runs
import io.mockk.unmockkAll
import io.mockk.verify
import io.paritytech.polkadotapp.tools_media_connection_impl.AudioCaptureState
import io.paritytech.polkadotapp.tools_media_connection_impl.RealCallAudioOwnership
import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.HostMediaError
import uniffi.truapi.HostRejection
import uniffi.truapi.MediaBackendCommand
import uniffi.truapi.MediaBackendEvent
import uniffi.truapi.MediaBackendResponse
import uniffi.truapi.MediaConsentRequest
import uniffi.truapi.MediaLocalTracks
import uniffi.truapi.MediaOperationFailure
import uniffi.truapi.NativeMediaEventSink
import uniffi.truapi.ProductContext

@OptIn(ExperimentalCoroutinesApi::class)
class RealNativeMediaBackendTest {
    private val appOps = mockk<AppOpsManager>(relaxed = true)
    private val audioManager = mockk<AudioManager>(relaxed = true)
    private val context = mockk<Context>(relaxed = true) {
        every { packageName } returns "app"
        every { getSystemService(AppOpsManager::class.java) } returns appOps
        every { getSystemService(AudioManager::class.java) } returns audioManager
    }
    private val core = mockk<WebRtcCore>(relaxed = true) {
        every { audioCaptureState } returns MutableStateFlow(AudioCaptureState.IDLE)
    }
    private val callAudioOwnership = RealCallAudioOwnership()
    private val product = mockk<ProductContext> { every { productId.value } returns PRODUCT }
    private val events = mutableListOf<MediaBackendEvent>()
    private val sink = mockk<NativeMediaEventSink> { every { publish(capture(events)) } just runs }
    private var confirmCalling: suspend () -> Boolean = { true }
    private val backend by lazy {
        RealNativeMediaBackend(context, core, mockk(), callAudioOwnership, PRODUCT) { confirmCalling() }
            .also { it.subscribe(product, RUNTIME, sink) }
    }

    @Before
    fun setUp() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
        mockkObject(MediaServiceLeases)
        coEvery { MediaServiceLeases.acquire(any(), any(), any()) } just runs
        every { MediaServiceLeases.release(any(), any()) } just runs
        mockkObject(NativeMediaService.Companion)
        every { NativeMediaService.indicatorAvailable(any()) } returns true
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
        unmockkAll()
    }

    // Every open product has a backend, so one without a call has to cost nothing.
    @Test
    fun `the device is watched from the first call to the last`() = backendTest {
        backend
        verify(exactly = 0) { appOps.startWatchingMode(any<String>(), any(), any<AppOpsManager.OnOpChangedListener>()) }
        verify(exactly = 0) { audioManager.registerAudioDeviceCallback(any(), any()) }

        open(FIRST_CALL)
        assertTrue(backend.hasLiveCall)
        verify(exactly = 2) { appOps.startWatchingMode(any<String>(), any(), any<AppOpsManager.OnOpChangedListener>()) }
        verify(exactly = 1) { audioManager.registerAudioDeviceCallback(any<AudioDeviceCallback>(), any()) }

        backend.command(product, RUNTIME, MediaBackendCommand.CloseSession(FIRST_CALL))
        assertFalse(backend.hasLiveCall)
        verify(exactly = 1) { appOps.stopWatchingMode(any()) }
        verify(exactly = 1) { audioManager.unregisterAudioDeviceCallback(any()) }
    }

    @Test
    fun `a chat call ends the call of the product, which hears that the host did it`() = backendTest {
        open(FIRST_CALL)

        callAudioOwnership.startChatCall()

        val ended = events.filterIsInstance<MediaBackendEvent.HostEnded>().map { it.sessionId.toList() }
        assertEquals(listOf(FIRST_CALL.toList()), ended)
        assertFalse(backend.hasLiveCall)
    }

    @Test
    fun `a product cannot call during a chat call`() = backendTest {
        callAudioOwnership.startChatCall()

        assertEquals(unavailable(), open(FIRST_CALL))
        assertFalse(backend.hasLiveCall)

        callAudioOwnership.endChatCall()
        assertEquals(MediaBackendResponse.Done, open(SECOND_CALL))
    }

    // The core stores the answer, so a prompt nobody saw must not become a refusal.
    @Test
    fun `a calling prompt that could not be shown is a failure, not an answer`() = backendTest {
        confirmCalling = { throw HostRejection.Rejected("off screen") }

        val response = backend.command(
            product,
            RUNTIME,
            MediaBackendCommand.RequestConsent(OPERATION, MediaConsentRequest.Calling(ByteArray(32), ByteArray(32))),
        )

        assertEquals(unavailable(), response)
    }

    // A call left open keeps polling the device, so the virtual time of the test would never run out.
    private fun backendTest(body: suspend TestScope.() -> Unit) = runTest {
        try {
            body()
        } finally {
            backend.close()
        }
    }

    private suspend fun open(session: ByteArray) =
        backend.command(product, RUNTIME, MediaBackendCommand.OpenSession(session, session, NO_TRACKS))

    private fun unavailable() =
        MediaBackendResponse.Rejected(MediaOperationFailure.Domain(HostMediaError.DeviceUnavailable))

    private companion object {
        const val PRODUCT = "product.dot"
        const val RUNTIME = 1uL
        val FIRST_CALL = ByteArray(32) { 1 }
        val SECOND_CALL = ByteArray(32) { 2 }
        val OPERATION = ByteArray(32) { 3 }
        val NO_TRACKS = MediaLocalTracks(false, false, false, null, null)
    }
}
