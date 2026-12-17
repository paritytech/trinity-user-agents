package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.Manifest
import android.app.AppOpsManager
import android.content.Context
import android.content.pm.PackageManager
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
import io.mockk.verify
import io.paritytech.polkadotapp.tools_media_connection_impl.AudioCaptureState
import io.paritytech.polkadotapp.tools_media_connection_impl.RealCallAudioOwnership
import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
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
import org.junit.Assert.assertFalse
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
import uniffi.truapi.MediaBackendEvent
import uniffi.truapi.MediaBackendResponse
import uniffi.truapi.MediaCameraKind
import uniffi.truapi.MediaConsentRequest
import uniffi.truapi.MediaLocalTracks
import uniffi.truapi.MediaOperationFailure
import uniffi.truapi.MediaRevocationSource
import uniffi.truapi.MediaRevokedPermission
import uniffi.truapi.NativeMediaEventSink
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
    private val events = mutableListOf<MediaBackendEvent>()
    private val sink = mockk<NativeMediaEventSink> { every { publish(capture(events)) } just runs }
    private val product = mockk<ProductContext> { every { productId.value } returns PRODUCT }
    private var confirmCalling: suspend () -> Boolean = { true }
    private val backend by lazy {
        RealNativeMediaBackend(context, core, mockk(), RealCallAudioOwnership(), PRODUCT) { confirmCalling() }
            .also { it.subscribe(product, RUNTIME, sink) }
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

    @Test
    fun `a switch that fails at commit brings the first camera back`() = callTest {
        setCamera(MediaCameraKind.REAR)
        every { anyConstructed<NativeMediaAudio>().select(any()) } throws MediaDomainFailure(HostMediaError.DeviceUnavailable)

        val response = command(MediaBackendCommand.CommitOperation(SWITCH))

        assertEquals(rejected(HostMediaError.DeviceUnavailable), response)
        assertEquals(setOf("front"), running)
    }

    @Test
    fun `taking the camera permission away ends the call`() = callTest {
        assertEndsWithoutCameraPermission(SWITCH)
    }

    @Test
    fun `taking the camera permission away ends a call that is still opening`() = runTest {
        command(MediaBackendCommand.OpenSession(CALL, OPEN, camera(MediaCameraKind.FRONT)))

        assertEndsWithoutCameraPermission(OPEN)
        backend.close()
    }

    // WebRTC closes a camera that opened and then failed, and reports every failed try.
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

    @Test
    fun `ending the calls of a page leaves its runtime open`() = callTest {
        backend.endRuntimes()

        assertCallEndedByHost()
        assertEquals(MediaBackendResponse.Done, command(MediaBackendCommand.OpenSession(CALL, SWITCH, camera(MediaCameraKind.FRONT))))
        assertEquals(MediaCameraKind.FRONT, commit())

        backend.endRuntimes()
        assertEquals(MediaBackendResponse.Done, command(MediaBackendCommand.CloseRuntime))
    }

    @Test
    fun `a page that is gone takes its calling question with it`() = runTest {
        confirmCalling = { awaitCancellation() }
        val consent = MediaBackendCommand.RequestConsent(OPEN, MediaConsentRequest.Calling(ByteArray(32), ByteArray(32)))
        val answer = async(UnconfinedTestDispatcher(testScheduler)) { command(consent) }

        backend.endRuntimes()

        assertEquals(rejected(HostMediaError.OperationCancelled), answer.await())
        confirmCalling = { true }
        assertEquals(rejected(HostMediaError.OperationCancelled), command(consent))
        assertEquals(MediaBackendResponse.Consent(true), command(consent.copy(operationId = SWITCH)))
        backend.close()
    }

    @Test
    fun `a page that is gone ends a call that still waits for the camera permission`() = runTest {
        every { context.checkPermission(Manifest.permission.CAMERA, any(), any()) } returns PackageManager.PERMISSION_DENIED
        mockkObject(NativeMediaPrompts)
        coEvery { NativeMediaPrompts.operatingSystemPermission(any(), any()) } coAnswers { awaitCancellation() }
        val opening = async(UnconfinedTestDispatcher(testScheduler)) {
            command(MediaBackendCommand.OpenSession(CALL, OPEN, camera(MediaCameraKind.FRONT)))
        }

        backend.endRuntimes()

        assertEquals(rejected(HostMediaError.OperationCancelled), opening.await())
        assertCallEndedByHost()
        backend.close()
    }

    private fun assertCallEndedByHost() {
        assertEquals(CALL.toList(), (events.last() as? MediaBackendEvent.HostEnded)?.sessionId?.toList())
        assertEquals(emptySet<String>(), running)
        assertFalse(backend.hasLiveCall)
        verify(exactly = 1) { MediaServiceLeases.release(any(), any()) }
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

    private suspend fun assertEndsWithoutCameraPermission(operation: ByteArray) {
        every { context.checkPermission(Manifest.permission.CAMERA, any(), any()) } returns PackageManager.PERMISSION_DENIED

        val response = command(MediaBackendCommand.CommitOperation(operation))

        val revoked = MediaBackendEvent.PermissionRevoked(MediaRevokedPermission.CAMERA, MediaRevocationSource.OPERATING_SYSTEM)
        assertEquals(rejected(HostMediaError.OperationCancelled), response)
        assertEquals(emptySet<String>(), running)
        assertEquals(revoked, events.last())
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

    private fun capturer(name: String, handler: CameraVideoCapturer.CameraEventsHandler): CameraVideoCapturer {
        opened++
        val observer = slot<CapturerObserver>()
        return mockk(relaxed = true) {
            every { initialize(any(), any(), capture(observer)) } just runs
            every { startCapture(any(), any(), any()) } answers {
                when (behaviour[name]) {
                    Behaviour.FAILS -> handler.onCameraError("refused")
                    Behaviour.HANGS -> running.add(name)
                    else -> {
                        if (behaviour[name] == Behaviour.STARTS_AT_SECOND_TRY) {
                            handler.onCameraClosed()
                            observer.captured.onCapturerStarted(false)
                        }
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
