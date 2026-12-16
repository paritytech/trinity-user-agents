package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.paritytech.polkadotapp.tools_media_connection_impl.AudioCaptureState
import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.webrtc.Camera2Enumerator
import org.webrtc.MediaStreamTrack
import org.webrtc.PeerConnection
import org.webrtc.VideoFrame
import org.webrtc.VideoSink
import org.webrtc.VideoTrack
import uniffi.truapi.MediaCameraKind
import uniffi.truapi.MediaRemoteState
import uniffi.truapi.MediaTrackState
import uniffi.truapi.MediaBackendEvent
import uniffi.truapi.MediaBackendPeerState
import uniffi.truapi.MediaDescriptionKind

class MediaRegressionActivity : Activity()

private class ShownPicture : VideoSink {
    val frames = AtomicInteger()
    var track: VideoTrack? = null
        private set
    var timesShown = 0
        private set

    fun show(next: VideoTrack?) {
        if (track === next) return
        track?.removeSink(this)
        track = next
        if (next == null) return
        next.addSink(this)
        timesShown++
    }

    override fun onFrame(frame: VideoFrame) {
        if (frame.rotatedWidth > 0 && frame.rotatedHeight > 0) frames.incrementAndGet()
    }
}

@RunWith(AndroidJUnit4::class)
class NativeMediaPeerInstrumentedTest {
    @Test
    fun receiveOnlyAnswererConnectsThenSendsCameraAcrossRenegotiations(): Unit = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val arguments = InstrumentationRegistry.getArguments()
        // No server configuration is needed for the direct host-to-host regression.
        // An explicitly supplied fixture adds TURN coverage without changing ICE policy.
        val servers = arguments.getString("mediaTurnUrl")?.let { turnUrl ->
            require(turnUrl.startsWith("turn:") || turnUrl.startsWith("turns:"))
            listOf(PeerConnection.IceServer.builder(turnUrl)
                .setUsername(requireNotNull(arguments.getString("mediaTurnUsername")))
                .setPassword(requireNotNull(arguments.getString("mediaTurnPassword")))
                .createIceServer())
        } ?: emptyList()
        val initialCameraPermission = context.checkSelfPermission(Manifest.permission.CAMERA)
        val initialMicrophonePermission = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
        val activity = instrumentation.startActivitySync(
            Intent(context, MediaRegressionActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        try {
            withTimeout(120_000) {
                withContext(Dispatchers.Main.immediate) {
                    coroutineScope {
                        val core = WebRtcCore(context)
                        val capture = NativeMediaCapture(context, core)
                        val events = Channel<Pair<Boolean, MediaBackendEvent>>(Channel.UNLIMITED)
                        val connected = mutableSetOf<Boolean>()
                        val directCandidates = mutableSetOf<Boolean>()
                        val described = mutableSetOf<Boolean>()
                        val advertisedIce = mapOf(true to NativeMediaLocalIce(), false to NativeMediaLocalIce())
                        val remote = mutableMapOf<Boolean, MediaRemoteState>()
                        val callerCamera = ShownPicture()
                        val callerScreen = ShownPicture()
                        val answererCamera = ShownPicture()
                        var closing = false
                        var answers = 0
                        var offersFromAnswerer = 0
                        lateinit var caller: NativeMediaPeer
                        lateinit var answerer: NativeMediaPeer
                        fun refreshPictures() {
                            callerCamera.show(if (closing) null else caller.picture(false))
                            callerScreen.show(if (closing) null else caller.picture(true))
                            answererCamera.show(if (closing) null else answerer.picture(false))
                        }
                        fun peer(offerer: Boolean) = NativeMediaPeer(
                            core = core,
                            servers = servers,
                            initialOfferer = offerer,
                            scope = this,
                            emit = { events.trySend(offerer to it) },
                            sessionId = ByteArray(32) { 1 },
                            participantId = ByteArray(32) { if (offerer) 2 else 3 },
                            picturesChanged = ::refreshPictures,
                            released = {},
                        )
                        caller = peer(true)
                        answerer = peer(false)
                        assertEquals(PeerConnection.IceTransportsType.ALL, caller.configuration.iceTransportsType)
                        assertEquals(PeerConnection.IceTransportsType.ALL, answerer.configuration.iceTransportsType)
                        val relay = launch {
                            for ((fromCaller, event) in events) {
                                val destination = if (fromCaller) answerer else caller
                                when (event) {
                                    is MediaBackendEvent.Description -> {
                                        assertEquals(
                                            "Renegotiation must preserve exactly microphone/camera/screen m-lines",
                                            listOf("audio", "video", "video"),
                                            event.description.sdp.lineSequence().filter { it.startsWith("m=") }
                                                .map { it.substringAfter("m=").substringBefore(' ') }.toList(),
                                        )
                                        described.add(fromCaller)
                                        advertisedIce.getValue(fromCaller).publish(event.description.sdp)
                                        if (event.description.sdp.lineSequence().any {
                                            it.startsWith("a=candidate:") && it.contains(" typ host")
                                        }) directCandidates.add(fromCaller)
                                        if (servers.isEmpty()) {
                                            assertTrue("Direct candidates must be embedded in the published description",
                                                event.description.sdp.contains("a=candidate:"))
                                        }
                                        if (event.description.kind == MediaDescriptionKind.ANSWER) answers++
                                        if (!fromCaller && event.description.kind == MediaDescriptionKind.OFFER) offersFromAnswerer++
                                        destination.description(event.description)
                                    }
                                    is MediaBackendEvent.IceCandidate -> {
                                        assertTrue("A candidate cannot precede its description", fromCaller in described)
                                        assertTrue("Embedded candidates must not be repeated as ICE messages",
                                            advertisedIce.getValue(fromCaller).candidate(org.webrtc.IceCandidate(
                                                event.candidate.mid, event.candidate.mlineIndex?.toInt() ?: -1,
                                                event.candidate.candidate)))
                                        if (event.candidate.candidate.contains(" typ host")) directCandidates.add(fromCaller)
                                        destination.candidate(event.candidate)
                                    }
                                    is MediaBackendEvent.PeerStateChanged -> {
                                        check(event.state != MediaBackendPeerState.FAILED) {
                                            "Native ${if (fromCaller) "caller" else "answerer"} failed"
                                        }
                                        if (event.state == MediaBackendPeerState.CONNECTED) connected.add(fromCaller)
                                    }
                                    is MediaBackendEvent.RemoteStateChanged -> remote[fromCaller] = event.state
                                    else -> error("Unexpected native peer event: ${event.javaClass.simpleName}")
                                }
                            }
                        }
                        try {
                            caller.setTracks(listOf(null, null, null))
                            answerer.setTracks(listOf(null, null, null))
                            answerer.start()
                            caller.start()
                            await("Both receive-only peers must reach CONNECTED without acquiring capture") {
                                connected.size == 2 && answers >= 1 && remote.size == 2
                            }
                            if (servers.isEmpty()) {
                                assertEquals("Both hosts must gather direct candidates without STUN or TURN",
                                    setOf(true, false), directCandidates)
                            }
                            remote.values.forEach {
                                assertEquals(MediaTrackState.OFF, it.microphone)
                                assertEquals(MediaTrackState.OFF, it.camera)
                                assertEquals(MediaTrackState.OFF, it.screen)
                            }
                            assertEquals(AudioCaptureState.IDLE, core.audioCaptureState.value)
                            assertNull(capture.microphone)
                            assertNull(capture.camera)
                            assertNull(capture.screen)
                            assertEquals(initialCameraPermission, context.checkSelfPermission(Manifest.permission.CAMERA))
                            assertEquals(initialMicrophonePermission, context.checkSelfPermission(Manifest.permission.RECORD_AUDIO))
                            assertEquals(0, callerCamera.frames.get())
                            Log.i(TAG, "receive-only CONNECTED on both peers; no capture or device grant changes")

                            withContext(Dispatchers.IO) {
                                instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.CAMERA)
                            }
                            assertTrue("A real Camera2 device is required; configure an owned emulator camera", Camera2Enumerator.isSupported(context))
                            assertFalse("No emulator/hardware camera was enumerated", Camera2Enumerator(context).deviceNames.isEmpty())
                            capture.camera(MediaCameraKind.FRONT) {}
                            capture.enable()
                            val previousAnswers = answers
                            answerer.setTracks(capture.tracks())
                            answerer.renegotiateLater()
                            await("Answerer camera must renegotiate and deliver decoded remote frames") {
                                answers > previousAnswers && offersFromAnswerer >= 1 &&
                                    capture.state(null).camera == MediaTrackState.LIVE &&
                                    remote[true]?.camera == MediaTrackState.LIVE && callerCamera.frames.get() >= 3
                            }
                            assertEquals(MediaTrackState.OFF, remote[true]?.microphone)
                            assertEquals(MediaTrackState.OFF, remote[true]?.screen)
                            Log.i(TAG, "answerer camera LIVE; decoded remote frames=${callerCamera.frames.get()}")

                            suspend fun renegotiate(peer: NativeMediaPeer, tracks: List<MediaStreamTrack?>, playing: List<ShownPicture>) {
                                val before = answers
                                peer.setTracks(tracks)
                                peer.renegotiateLater()
                                await("The renegotiation must complete") { answers > before }
                                val framesBefore = playing.map { it.frames.get() }
                                await("Every picture must keep playing after a renegotiation") {
                                    playing.indices.all { playing[it].frames.get() >= framesBefore[it] + 3 }
                                }
                            }
                            val camera = capture.tracks()
                            val cameraAndScreen = listOf(null, capture.camera, capture.camera)
                            renegotiate(caller, camera, listOf(callerCamera, answererCamera))
                            renegotiate(answerer, cameraAndScreen, listOf(callerCamera, callerScreen, answererCamera))
                            renegotiate(answerer, camera, listOf(callerCamera, answererCamera))
                            assertNull("A removed screen must leave", callerScreen.track)
                            assertEquals("The offerer must keep one camera picture throughout", 1, callerCamera.timesShown)
                            assertEquals("The answerer must keep one camera picture throughout", 1, answererCamera.timesShown)
                            renegotiate(caller, listOf(null, null, null), listOf(callerCamera))

                            val beforeDisable = answers
                            capture.disable()
                            answerer.setTracks(listOf(null, null, null))
                            answerer.renegotiateLater()
                            await("Camera removal must detach the receiver sink after renegotiation") {
                                answers > beforeDisable && remote[true]?.camera == MediaTrackState.OFF && callerCamera.track == null
                            }
                            val beforeResume = answers
                            val previousFrames = callerCamera.frames.get()
                            capture.enable()
                            answerer.setTracks(capture.tracks())
                            answerer.renegotiateLater()
                            await("The kept receiver track must deliver frames after a second camera enable") {
                                answers > beforeResume && remote[true]?.camera == MediaTrackState.LIVE && callerCamera.frames.get() >= previousFrames + 3
                            }
                            assertEquals(initialMicrophonePermission, context.checkSelfPermission(Manifest.permission.RECORD_AUDIO))
                            assertEquals(AudioCaptureState.IDLE, core.audioCaptureState.value)
                            Log.i(TAG, "camera OFF then LIVE again; decoded remote frames=${callerCamera.frames.get()}; microphone stayed idle")
                        } finally {
                            withContext(NonCancellable) {
                                closing = true
                                refreshPictures()
                                caller.close()
                                answerer.close()
                                relay.cancelAndJoin()
                                events.close()
                                capture.close()
                                core.peerConnectionFactory.dispose()
                                core.eglBase.release()
                            }
                        }
                    }
                }
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }

    private suspend fun await(message: String, condition: () -> Boolean) {
        try {
            withTimeout(30_000) { while (!condition()) delay(25) }
        } catch (failure: kotlinx.coroutines.TimeoutCancellationException) {
            throw AssertionError(message, failure)
        }
    }

    companion object {
        private const val TAG = "NativeMediaRegression"
    }
}
