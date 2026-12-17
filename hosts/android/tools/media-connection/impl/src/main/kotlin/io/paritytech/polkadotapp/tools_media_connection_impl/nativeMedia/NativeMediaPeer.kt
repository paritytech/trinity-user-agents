package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import io.paritytech.polkadotapp.tools_media_connection_impl.WebRtcCore
import io.paritytech.polkadotapp.tools_media_connection_impl.utils.SimplePeerConnectionObserver
import io.paritytech.polkadotapp.tools_media_connection_impl.utils.createAnswer
import io.paritytech.polkadotapp.tools_media_connection_impl.utils.createOffer
import io.paritytech.polkadotapp.tools_media_connection_impl.utils.setLocalDescription
import io.paritytech.polkadotapp.tools_media_connection_impl.utils.setRemoteDescription
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import org.webrtc.*
import uniffi.truapi.*

internal const val NATIVE_MEDIA_ICE_GATHERING_DEADLINE_MS = 1_000L
internal const val NATIVE_MEDIA_LOCAL_CANDIDATE_LIMIT = 256
private const val MAX_BUFFERED_REMOTE_CANDIDATES = 128
private val nativeMediaIceFieldSeparator = Regex("\\s+")
private val NAMED_ICE_FIELDS = setOf("raddr", "rport", "tcptype")
private val SLOT_TYPES = listOf(
    MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO,
    MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO,
    MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO,
)

/**
 * Confined to the peer's host dispatcher, like negotiation. Hold candidates until
 * the current local SDP is published, then send only candidates it did not carry.
 * Continual gathering has a per-description budget; optional excess is dropped.
 */
internal class NativeMediaLocalIce {
    private data class Key(val mline: Int, val fields: List<String>)
    private var active = true
    private var buffering = true
    private val pending = mutableListOf<IceCandidate>()
    private val advertised = mutableSetOf<Key>()
    private val ufrags = mutableListOf<String?>()

    fun begin() {
        active = true
        buffering = true
        pending.clear()
    }

    fun candidate(candidate: IceCandidate): Boolean {
        if (!active) return false
        if (buffering) {
            if (pending.size < NATIVE_MEDIA_LOCAL_CANDIDATE_LIMIT) pending.add(candidate)
            return false
        }
        if (advertised.size >= NATIVE_MEDIA_LOCAL_CANDIDATE_LIMIT) return false
        val fields = candidate.sdp.trim().split(nativeMediaIceFieldSeparator)
        val ufragIndex = fields.indexOf("ufrag")
        val ufrag = fields.getOrNull(ufragIndex + 1).takeIf { ufragIndex >= 0 }
        val expected = ufrags.getOrNull(candidate.sdpMLineIndex)
        // Delayed callbacks from an ICE generation replaced by a restart are stale.
        if (ufrag != null && expected != null && ufrag != expected) return false
        return advertised.add(key(candidate.sdpMLineIndex, fields))
    }

    fun publish(sdp: String): List<IceCandidate> {
        advertised.clear()
        ufrags.clear()
        var mline = -1
        var sessionUfrag: String? = null
        for (line in sdp.lineSequence()) {
            when {
                line.startsWith("m=") -> { mline++; ufrags.add(sessionUfrag) }
                line.startsWith("a=ice-ufrag:") -> {
                    val ufrag = line.substringAfter(':')
                    if (mline < 0) sessionUfrag = ufrag else ufrags[mline] = ufrag
                }
                mline >= 0 && line.startsWith("a=candidate:") &&
                    advertised.size < NATIVE_MEDIA_LOCAL_CANDIDATE_LIMIT ->
                    advertised.add(key(mline, line.substring(2).trim().split(nativeMediaIceFieldSeparator)))
            }
        }
        buffering = false
        val late = pending.filter(::candidate)
        pending.clear()
        return late
    }

    fun cancel() {
        active = false
        pending.clear()
        advertised.clear()
        ufrags.clear()
    }

    private fun key(mline: Int, fields: List<String>): Key {
        // WebRTC's SDP and callback serializers may differ in these extensions.
        // The ICE generation is checked separately against the SDP credentials.
        val named = fields.drop(8).chunked(2).filter { it.size == 2 && it.first() in NAMED_ICE_FIELDS }
        return Key(mline, fields.take(8) + named.flatten())
    }
}

/** No data channel and no application/Chat signaling. Every SDP/ICE message returns to Rust. */
internal class NativeMediaPeer(
    core: WebRtcCore,
    servers: List<PeerConnection.IceServer>,
    private val initialOfferer: Boolean,
    private val scope: CoroutineScope,
    private val emit: (MediaBackendEvent) -> Unit,
    private val sessionId: ByteArray,
    private val participantId: ByteArray,
    private val picturesChanged: () -> Unit,
    private val released: () -> Unit,
) : AutoCloseable {
    private val negotiation = Mutex()
    private var closed = false
    private var ignoreOffer = false
    private var ready = false
    private var dirty = false
    private val candidates = mutableListOf<IceCandidate>()
    private val remote = arrayOfNulls<MediaStreamTrack>(3)
    private val connection: PeerConnection
    private var slots = emptyList<RtpTransceiver>()
    private var localTracks: List<MediaStreamTrack?> = listOf(null, null, null)
    private var applyingRemoteDescription = false
    private val localIce = NativeMediaLocalIce()
    private var gatheringComplete: CompletableDeferred<Unit>? = null

    internal lateinit var configuration: PeerConnection.RTCConfiguration
        private set

    init {
        val observer = object : SimplePeerConnectionObserver() {
            override fun onIceGatheringChange(state: PeerConnection.IceGatheringState) {
                background {
                    if (state == PeerConnection.IceGatheringState.COMPLETE &&
                        connection.iceGatheringState() == PeerConnection.IceGatheringState.COMPLETE) {
                        gatheringComplete?.complete(Unit)
                    }
                }
            }
            override fun onDataChannel(channel: DataChannel) { channel.close(); channel.dispose() }
            override fun onRenegotiationNeeded() { renegotiateLater() }
            override fun onTrack(transceiver: RtpTransceiver?) {
                background {
                    if (applyingRemoteDescription || slots.isEmpty()) return@background
                    refreshRemoteTracks()
                    publishRemoteState()
                    picturesChanged()
                }
            }
            override fun onIceCandidate(iceCandidate: IceCandidate) {
                background {
                    if (localIce.candidate(iceCandidate)) emitCandidate(iceCandidate)
                }
            }
            override fun onConnectionChange(newState: PeerConnection.PeerConnectionState) {
                background {
                    val mapped = when (newState) {
                        PeerConnection.PeerConnectionState.CONNECTED -> MediaBackendPeerState.CONNECTED
                        PeerConnection.PeerConnectionState.DISCONNECTED -> MediaBackendPeerState.RECONNECTING
                        PeerConnection.PeerConnectionState.FAILED -> MediaBackendPeerState.FAILED
                        PeerConnection.PeerConnectionState.CLOSED -> MediaBackendPeerState.CLOSED
                        else -> MediaBackendPeerState.CONNECTING
                    }
                    emit(MediaBackendEvent.PeerStateChanged(sessionId, participantId, mapped))
                    publishRemoteState()
                    picturesChanged()
                }
            }
        }
        connection = createNativeMediaPeerConnection(servers) { config ->
            configuration = config
            core.peerConnectionFactory.createPeerConnection(config, observer)
        }
        if (initialOfferer) slots = try {
            SLOT_TYPES.map { requireNotNull(connection.addTransceiver(it, RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.RECV_ONLY))) }
        } catch (failure: Throwable) {
            connection.dispose()
            throw failure
        }
    }

    fun setTracks(tracks: List<MediaStreamTrack?>) {
        check(!closed)
        check(tracks.size == 3)
        localTracks = tracks
        if (slots.isNotEmpty()) bindLocalTracks()
        dirty = true
    }

    private fun bindLocalTracks() {
        slots.forEachIndexed { index, slot ->
            check(slot.sender.setTrack(localTracks[index], false))
            check(slot.setDirection(if (localTracks[index] == null) RtpTransceiver.RtpTransceiverDirection.RECV_ONLY else RtpTransceiver.RtpTransceiverDirection.SEND_RECV))
        }
    }

    private fun adoptRemoteSlots() {
        // getTransceivers() disposes the wrappers it returned before, with the tracks the pictures draw.
        if (slots.isEmpty()) slots = connection.transceivers
        check(slots.map { it.mediaType } == SLOT_TYPES)
        check(slots.map { it.mid } == requireNotNull(connection.remoteDescription).mids())
        // A commit may have changed intent while SRD was suspended. Bind the latest
        // tracks now, without waiting for readiness or holding a session transaction.
        bindLocalTracks()
        refreshRemoteTracks()
    }

    private fun SessionDescription.mids() =
        description.lineSequence().filter { it.startsWith("a=mid:") }.map { it.removePrefix("a=mid:") }.toList()

    private fun refreshRemoteTracks() {
        slots.forEachIndexed { index, slot -> remote[index] = slot.receiver.track() }
    }

    suspend fun start() = observeNegotiation { ready = true; if (initialOfferer) renegotiate() }

    private suspend fun renegotiate() = negotiation.withLock {
        if (!ready || closed || !dirty || (!initialOfferer && connection.remoteDescription == null)) return@withLock
        if (connection.signalingState() != PeerConnection.SignalingState.STABLE) return@withLock
        dirty = false
        publishLocalDescription(awaitWhileOpen { connection.createOffer() }, MediaDescriptionKind.OFFER)
    }

    suspend fun description(description: MediaDescription) = observeNegotiation { negotiation.withLock {
        check(!closed)
        val offer = description.kind == MediaDescriptionKind.OFFER
        val collision = offer && connection.signalingState() != PeerConnection.SignalingState.STABLE
        ignoreOffer = initialOfferer && collision
        if (ignoreOffer) return@withLock
        if (collision) {
            localIce.cancel()
            awaitWhileOpen { connection.setLocalDescription(SessionDescription(SessionDescription.Type.ROLLBACK, "")) }
        }
        applyingRemoteDescription = true
        try {
            val type = if (offer) SessionDescription.Type.OFFER else SessionDescription.Type.ANSWER
            awaitWhileOpen { connection.setRemoteDescription(SessionDescription(type, description.sdp)) }
            adoptRemoteSlots()
        } finally {
            applyingRemoteDescription = false
        }
        candidates.forEach { check(connection.addIceCandidate(it)) }
        candidates.clear()
        if (offer) {
            dirty = false
            publishLocalDescription(awaitWhileOpen { connection.createAnswer() }, MediaDescriptionKind.ANSWER)
        }
        publishRemoteState()
        picturesChanged()
        if (dirty) renegotiateLater()
    } }

    suspend fun candidate(value: MediaIceCandidate) = observeNegotiation { negotiation.withLock {
        if (closed || ignoreOffer) return@withLock
        val candidate = IceCandidate(value.mid, value.mlineIndex?.toInt() ?: -1, value.candidate)
        if (connection.remoteDescription == null) {
            check(candidates.size < MAX_BUFFERED_REMOTE_CANDIDATES)
            candidates.add(candidate)
        } else check(connection.addIceCandidate(candidate))
    } }

    fun renegotiateLater() { background { renegotiate() } }

    private fun background(action: suspend () -> Unit) {
        scope.launch { observeNegotiation(action) }
    }

    private suspend fun observeNegotiation(action: suspend () -> Unit) {
        if (closed) return
        try {
            action()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            if (!closed) {
                emit(MediaBackendEvent.PeerStateChanged(sessionId, participantId, MediaBackendPeerState.FAILED))
                close()
            }
        }
    }

    fun picture(screen: Boolean): VideoTrack? {
        val index = if (screen) 2 else 1
        return (remote[index] as? VideoTrack)?.takeIf { remoteState(index) == MediaTrackState.LIVE }
    }

    private fun remoteState(index: Int): MediaTrackState {
        if (slots.isEmpty()) return MediaTrackState.OFF
        val direction = slots[index].currentDirection
        if (direction != RtpTransceiver.RtpTransceiverDirection.RECV_ONLY && direction != RtpTransceiver.RtpTransceiverDirection.SEND_RECV) return MediaTrackState.OFF
        val track = remote[index] ?: return MediaTrackState.STARTING
        return if (track.state() == MediaStreamTrack.State.LIVE && connection.connectionState() == PeerConnection.PeerConnectionState.CONNECTED) MediaTrackState.LIVE else MediaTrackState.INTERRUPTED
    }

    private fun publishRemoteState() {
        if (!closed) emit(MediaBackendEvent.RemoteStateChanged(sessionId, participantId, MediaRemoteState(remoteState(0), remoteState(1), remoteState(2))))
    }

    // close() frees the native connection, which can happen between the native callback and this coroutine resuming.
    private suspend inline fun <T> awaitWhileOpen(negotiate: () -> T): T {
        val value = negotiate()
        check(!closed) { "Media peer closed" }
        return value
    }

    private fun emitCandidate(candidate: IceCandidate) {
        if (closed) return
        emit(MediaBackendEvent.IceCandidate(sessionId, participantId,
            MediaIceCandidate(candidate.sdp, candidate.sdpMid, candidate.sdpMLineIndex.takeIf { it >= 0 }?.toUShort())))
    }

    private suspend fun publishLocalDescription(description: SessionDescription, kind: MediaDescriptionKind) {
        localIce.begin()
        var published = false
        try {
            awaitWhileOpen { connection.setLocalDescription(description) }
            currentCoroutineContext().ensureActive()
            // Install after SLD so a queued Complete from the previous ICE
            // generation cannot satisfy this generation's gathering wait.
            val complete = CompletableDeferred<Unit>()
            gatheringComplete = complete
            if (connection.iceGatheringState() != PeerConnection.IceGatheringState.COMPLETE) {
                withTimeoutOrNull(NATIVE_MEDIA_ICE_GATHERING_DEADLINE_MS) { complete.await() }
            }
            currentCoroutineContext().ensureActive()
            if (closed) return
            val current = requireNotNull(connection.localDescription)
            val late = localIce.publish(current.description)
            emit(MediaBackendEvent.Description(sessionId, participantId, MediaDescription(kind, current.description)))
            published = true
            late.forEach(::emitCandidate)
        } finally {
            gatheringComplete = null
            if (!published) localIce.cancel()
        }
    }

    override fun close() {
        if (closed) return
        closed = true
        gatheringComplete?.cancel()
        gatheringComplete = null
        localIce.cancel()
        candidates.clear()
        remote.fill(null)
        released()
        runCatching { picturesChanged() }
        runCatching { connection.close() }
        runCatching { connection.dispose() }
    }
}

internal inline fun <T : Any> createNativeMediaPeerConnection(
    servers: List<PeerConnection.IceServer>,
    create: (PeerConnection.RTCConfiguration) -> T?,
): T {
    val config = PeerConnection.RTCConfiguration(servers).apply {
        sdpSemantics = PeerConnection.SdpSemantics.UNIFIED_PLAN
        bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
        rtcpMuxPolicy = PeerConnection.RtcpMuxPolicy.REQUIRE
        // TURN augments direct connectivity; it is never required for Media.
        iceTransportsType = PeerConnection.IceTransportsType.ALL
        continualGatheringPolicy = PeerConnection.ContinualGatheringPolicy.GATHER_CONTINUALLY
    }
    try {
        return requireNotNull(create(config))
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        if (servers.isEmpty()) throw failure
    }
    // Native WebRTC can reject otherwise well-formed optional server configuration.
    config.iceServers = emptyList()
    return requireNotNull(create(config))
}
