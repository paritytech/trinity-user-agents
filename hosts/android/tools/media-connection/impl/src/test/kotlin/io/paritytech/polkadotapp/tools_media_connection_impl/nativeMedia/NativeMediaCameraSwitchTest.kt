package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.AppOpsManager
import android.content.Context
import android.hardware.camera2.CameraManager
import android.media.AudioManager
import android.os.Handler
import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.mockkObject
import io.mockk.mockkStatic
import io.mockk.runs
import io.mockk.slot
import io.mockk.unmockkAll
import io.paritytech.polkadotapp.tools_media_connection_impl.AudioCaptureState
import io.paritytech.polkadotapp.tools_media_connection_impl.RealCallAudioOwnership
import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.webrtc.Camera2Enumerator
import org.webrtc.CameraVideoCapturer
import org.webrtc.CapturerObserver
import org.webrtc.MediaStreamTrack
import org.webrtc.SurfaceTextureHelper
import org.webrtc.VideoTrack
import uniffi.truapi.HostMediaError
import uniffi.truapi.MediaAudioRoute
import uniffi.truapi.MediaBackendCommand
import uniffi.truapi.MediaBackendResponse
import uniffi.truapi.MediaCameraKind
import uniffi.truapi.MediaLocalTracks
import uniffi.truapi.MediaOperationFailure
import uniffi.truapi.ProductContext

@OptIn(ExperimentalCoroutinesApi::class)
class NativeMediaCameraSwitchTest {
    private enum class Behaviour { STARTS, STARTS_AT_SECOND_TRY, HANGS, FAILS }

    private val running = mutableSetOf<String>()
    private val behaviour = mutableMapOf("front" to Behaviour.STARTS, "rear" to Behaviour.STARTS)
    private var devices = arrayOf("front", "rear")
    private var opened = 0
    private val context = mockk<Context>(relaxed = true) {
        every { getSystemService(AppOpsManager::class.java) } returns mockk(relaxed = true)
        every { getSystemService(AudioManager::class.java) } returns mockk(relaxed = true)
        every { getSystemService(Context.CAMERA_SERVICE) } returns mockk<CameraManager>(relaxed = true)
    }
    private val core = mockk<WebRtcCore>(relaxed = true) {
        every { audioCaptureState } returns MutableStateFlow(AudioCaptureState.IDLE)
        every { peerConnectionFactory } returns mockk(relaxed = true) {
            every { createVideoTrack(any(), any()) } returnsMany List(3) { videoTrack() }
        }
    }
    private val product = mockk<ProductContext> { every { productId.value } returns PRODUCT }
    private val backend by lazy {
        RealNativeMediaBackend(context, core, mockk(), RealCallAudioOwnership(), PRODUCT) { true }
            .also { it.subscribe(product, RUNTIME, mockk(relaxed = true)) }
    }

    @Before
    fun setUp() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
        mockkObject(MediaServiceLeases)
        coEvery { MediaServiceLeases.acquire(any(), any(), any()) } just runs
        mockkObject(NativeMediaService.Companion)
        every { NativeMediaService.indicatorAvailable(any()) } returns true
        mockkStatic(SurfaceTextureHelper::class)
        every { SurfaceTextureHelper.create(any(), any()) } returns mockk(relaxed = true)
        mockkConstructor(Handler::class)
        every { anyConstructed<Handler>().post(any()) } answers { firstArg<Runnable>().run().let { true } }
        mockkConstructor(NativeMediaAudio::class)
        every { anyConstructed<NativeMediaAudio>().select(any()) } returns MediaAudioRoute.SPEAKER
        every { anyConstructed<NativeMediaAudio>().current() } returns MediaAudioRoute.SPEAKER
        every { anyConstructed<NativeMediaAudio>().close() } just runs
        mockkConstructor(Camera2Enumerator::class)
        every { anyConstructed<Camera2Enumerator>().deviceNames } answers { devices }
        every { anyConstructed<Camera2Enumerator>().isFrontFacing(any()) } answers { firstArg<String>() == "front" }
        every { anyConstructed<Camera2Enumerator>().isBackFacing(any()) } answers { firstArg<String>() == "rear" }
        every { anyConstructed<Camera2Enumerator>().createCapturer(any(), any()) } answers { capturer(firstArg(), secondArg()) }
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
        unmockkAll()
    }

    @Test
    fun `asking for the other camera switches to it and reports it`() = callTest {
        assertEquals(MediaBackendResponse.Done, setCamera(MediaCameraKind.REAR))

        assertEquals(MediaCameraKind.REAR, commit())
        assertEquals(setOf("rear"), running)
    }

    @Test
    fun `a change that names no camera or the one in use keeps it`() = callTest {
        setCamera(null)
        assertEquals(MediaCameraKind.FRONT, commit())

        setCamera(MediaCameraKind.FRONT)
        assertEquals(MediaCameraKind.FRONT, commit())
        assertEquals(1, opened)
    }

    @Test
    fun `a phone without the other camera keeps the one it has`() = callTest {
        devices = arrayOf("front")

        setCamera(MediaCameraKind.REAR)

        assertEquals(MediaCameraKind.FRONT, commit())
        assertEquals(1, opened)
    }

    @Test
    fun `a switch that is cancelled brings the first camera back`() = callTest {
        behaviour["rear"] = Behaviour.HANGS
        val switch = async(UnconfinedTestDispatcher(testScheduler)) { setCamera(MediaCameraKind.REAR) }
        assertEquals(setOf("rear"), running)

        command(MediaBackendCommand.CancelOperation(SWITCH))

        assertEquals(rejected(HostMediaError.OperationCancelled), switch.await())
        assertEquals(setOf("front"), running)
    }

    @Test
    fun `a camera that does not open brings the first camera back`() = callTest {
        behaviour["rear"] = Behaviour.FAILS

        assertEquals(rejected(HostMediaError.DeviceUnavailable), setCamera(MediaCameraKind.REAR))
        assertEquals(setOf("front"), running)
    }

    // WebRTC reports every failed try, and the camera that was just stopped can still hold the device.
    @Test
    fun `a camera that opens at the second try is no failure`() = callTest {
        behaviour["rear"] = Behaviour.STARTS_AT_SECOND_TRY

        assertEquals(MediaBackendResponse.Done, setCamera(MediaCameraKind.REAR))
        assertEquals(MediaCameraKind.REAR, commit())
    }

    // The replaced change unwinds after the next one began, and must leave its camera alone.
    @Test
    fun `a change that replaces a pending switch decides which camera runs`() {
        Dispatchers.setMain(StandardTestDispatcher())
        callTest {
            behaviour["rear"] = Behaviour.HANGS
            val replaced = async { setCamera(MediaCameraKind.REAR, REPLACED) }
            runCurrent()
            behaviour["rear"] = Behaviour.STARTS

            assertEquals(MediaBackendResponse.Done, setCamera(MediaCameraKind.REAR))

            assertEquals(rejected(HostMediaError.OperationCancelled), replaced.await())
            assertEquals(setOf("rear"), running)
            assertEquals(MediaCameraKind.REAR, commit())
        }
    }

    @Test
    fun `tracks cannot change before the call they belong to is committed`() = runTest {
        command(MediaBackendCommand.OpenSession(CALL, OPEN, camera(MediaCameraKind.FRONT)))

        assertEquals(rejected(HostMediaError.InvalidState), setCamera(MediaCameraKind.REAR))
        assertEquals(setOf("front"), running)
        command(MediaBackendCommand.CloseRuntime)
        backend.close()
    }

    private fun callTest(body: suspend TestScope.() -> Unit) = runTest {
        try {
            command(MediaBackendCommand.OpenSession(CALL, OPEN, camera(MediaCameraKind.FRONT)))
            assertEquals(MediaCameraKind.FRONT, commit(OPEN))
            body()
        } finally {
            command(MediaBackendCommand.CloseRuntime)
            assertEquals(emptySet<String>(), running)
            backend.close()
        }
    }

    private suspend fun command(command: MediaBackendCommand) = backend.command(product, RUNTIME, command)

    private suspend fun setCamera(kind: MediaCameraKind?, operation: ByteArray = SWITCH) =
        command(MediaBackendCommand.SetTracks(CALL, operation, 1uL, camera(kind)))

    private suspend fun commit(operation: ByteArray = SWITCH): MediaCameraKind? =
        (command(MediaBackendCommand.CommitOperation(operation)) as MediaBackendResponse.LocalState).state.cameraKind

    private fun camera(kind: MediaCameraKind?) = MediaLocalTracks(false, true, false, kind, null)

    private fun rejected(error: HostMediaError) = MediaBackendResponse.Rejected(MediaOperationFailure.Domain(error))

    private fun videoTrack() = mockk<VideoTrack>(relaxed = true) {
        every { state() } returns MediaStreamTrack.State.LIVE
        every { setEnabled(any()) } returns true
    }

    private fun capturer(name: String, events: CameraVideoCapturer.CameraEventsHandler): CameraVideoCapturer {
        opened++
        val observer = slot<CapturerObserver>()
        return mockk(relaxed = true) {
            every { initialize(any(), any(), capture(observer)) } just runs
            every { startCapture(any(), any(), any()) } answers {
                when (behaviour[name]) {
                    Behaviour.FAILS -> events.onCameraError("refused")
                    Behaviour.HANGS -> running.add(name)
                    else -> {
                        if (behaviour[name] == Behaviour.STARTS_AT_SECOND_TRY) observer.captured.onCapturerStarted(false)
                        running.add(name)
                        observer.captured.onCapturerStarted(true)
                    }
                }
            }
            every { stopCapture() } answers { running.remove(name) }
        }
    }

    private companion object {
        const val PRODUCT = "product.dot"
        const val RUNTIME = 1uL
        val CALL = ByteArray(32) { 1 }
        val OPEN = ByteArray(32) { 2 }
        val SWITCH = ByteArray(32) { 3 }
        val REPLACED = ByteArray(32) { 4 }
    }
}
