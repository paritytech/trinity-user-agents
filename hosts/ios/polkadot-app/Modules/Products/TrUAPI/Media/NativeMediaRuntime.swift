import AVFoundation
import Foundation
import StructuredConcurrency
import TrUAPIHost
import WebRTC

/// The calls of one connection a product opened.
@MainActor
final class NativeMediaRuntime {
    @MainActor final class Pending {
        let sessionId: Data
        let revision: UInt64
        var cancelled = false
        var capture: NativeMediaCapture?
        var preparing = false
        init(sessionId: Data = Data(), revision: UInt64 = 0) { self.sessionId = sessionId; self.revision = revision }
    }

    static var captureOwner: UUID?
    nonisolated static let configuration = WebRTCConfigFactory(
        turnService: TURNCredentialsService(
            requestFactory: TURNCredentialsRequestFactory(), tokenProvider: JWTTokenManager.shared
        ),
        allowsDirectFallback: true,
        fallbackStunUrls: AppConfig.WebRTC.stunUrls
    )
    let owner = UUID()
    let productId: String
    let emit: (MediaBackendEvent) -> Void
    let audioDevice = NativeMediaAudioDevice()
    lazy var factory = WebRTCPeerConnectionFactoryProvider.make(audioDevice: audioDevice)
    /// WebRTC opens the audio device with its first connection and closes it with its last, while a
    /// committed call owns audio before anyone joins.
    var audioHold: RTCPeerConnection?
    let configuration: WebRTCConfigMaking
    let authorizeCapture: (AVMediaType) async -> Bool
    let logger: LoggerProtocol
    let presentation: NativeMediaPresentation
    let compositor = NativeMediaCompositor()
    var sessionId: Data?
    var capture: NativeMediaCapture?
    var intentRevision: UInt64 = 0
    var pending: [Data: Pending] = [:]
    var cancelled: Set<Data> = []
    var promptOperation: Data?
    var peers: [Data: NativeMediaPeer] = [:]
    var peerGenerations: [Data: UUID] = [:]
    var remotePictures: [Data: [RTCVideoTrack?]] = [:]
    var surfaces: [MediaSurface] = []
    var observation: Task<Void, Never>?
    var notifications: [NSObjectProtocol] = []
    var lastState: MediaLocalState?
    var audioInterrupted = false
    var committing = false
    let senderMutations = SerialOperationQueue()
    /// Separate from `senderMutations`, so a peer can join while a preparation waits for the user.
    let preparations = SerialOperationQueue()
    var closed = false

    init(
        productId: String,
        configuration: WebRTCConfigMaking = NativeMediaRuntime.configuration,
        authorizeCapture: @escaping (AVMediaType) async -> Bool = NativeMediaCapture.authorize,
        logger: LoggerProtocol = Logger.shared,
        emit: @escaping (MediaBackendEvent) -> Void
    ) {
        self.productId = productId; self.emit = emit
        self.configuration = configuration
        self.authorizeCapture = authorizeCapture
        self.logger = logger
        presentation = NativeMediaPresentation(productId: productId)
        compositor.onViewport = { [weak self] viewport in
            self?.surfaces = []
            self?.emit(.viewportChanged(viewport: viewport))
        }
        presentation.onEnd = { [weak self] in self?.endedByHost() }
        presentation.onMute = { [weak self] muted in
            self?.audioDevice.setMuted(muted)
            self?.publishLocal()
        }
        presentation.onScreenStop = { [weak self] in self?.screenStopped() }
        presentation.onAudioActivation = { [weak self] active in
            guard let self else { return }
            audioInterrupted = !active
            CallAudioSessionManager.shared.activateMedia(owner: owner, active: active)
            audioDevice.setActive(active)
            publishLocal()
        }
        notifications.append(NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            let raw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            let options = AVAudioSession.InterruptionOptions(
                rawValue: notification.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
            )
            MainActor.assumeIsolated {
                guard let self else { return }
                let mayResume = raw == AVAudioSession.InterruptionType.ended.rawValue && options
                    .contains(.shouldResume)
                self.audioInterrupted = !mayResume
                self.audioDevice.setActive(!self.audioInterrupted)
                self.publishLocal()
            }
        })
        notifications.append(NotificationCenter.default.addObserver(
            forName: NativeMediaBackend.permissionRevokedNotification,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            guard notification.userInfo?["productId"] as? String == productId,
                  let permission = notification.userInfo?["permission"] as? MediaRevokedPermission else { return }
            MainActor.assumeIsolated {
                guard let self, !self.closed else { return }
                func requires(_ tracks: MediaLocalTracks) -> Bool {
                    switch permission {
                    case .calling: true
                    case .microphone: tracks.microphone
                    case .camera: tracks.camera
                    }
                }
                if permission == .calling || self.capture.map({ requires($0.intent) }) == true {
                    self.authorityLost()
                } else {
                    // Cancel only dependent preparation; withdrawing an
                    // unused device must not destroy a receive-only call.
                    for (id, operation) in self.pending {
                        if let prepared = operation.capture, requires(prepared.intent) { self.cancel(id) }
                    }
                }
                self.emit(.permissionRevoked(permission: permission, source: .product))
            }
        })
    }

    // swiftlint:disable:next cyclomatic_complexity
    func command(_ command: MediaBackendCommand) async throws -> MediaBackendResponse {
        guard !closed else { throw NativeMediaError.Closed }
        switch command {
        case let .requestConsent(operationId, request):
            return try await consent(operationId: operationId, request: request)
        case let .openSession(sessionId, operationId, tracks):
            return try await queuePrepare(
                sessionId: sessionId,
                operationId: operationId,
                revision: 0,
                tracks: tracks,
                opening: true
            )
        case let .setTracks(sessionId, operationId, revision, tracks):
            return try await queuePrepare(
                sessionId: sessionId,
                operationId: operationId,
                revision: revision,
                tracks: tracks,
                opening: false
            )
        case let .commitOperation(operationId):
            return try await senderMutations.run { try await self.commit(operationId) }
        case let .cancelOperation(operationId):
            cancel(operationId); return .done
        case let .closeSession(sessionId):
            if self.sessionId == sessionId {
                await closeSession()
            } else {
                for (id, operation) in pending where operation.sessionId == sessionId {
                    cancel(id)
                }
            }
            return .done
        case let .createPeer(sessionId, participantId, offerer):
            return try await queueCreatePeer(sessionId: sessionId, participantId: participantId, offerer: offerer)
        case let .applyDescription(sessionId, participantId, description):
            try requireSession(sessionId)
            guard let peer = peers[participantId] else { throw NativeMediaFailure.domain(.invalidState) }
            try await peer.apply(description); return .done
        case let .addIceCandidate(sessionId, participantId, candidate):
            try requireSession(sessionId)
            guard let peer = peers[participantId] else { throw NativeMediaFailure.domain(.invalidState) }
            try await peer.add(candidate); return .done
        case let .removePeer(sessionId, participantId):
            if self.sessionId == sessionId { await removePeer(participantId) }
            return .done
        case let .setSurfaces(sessionId, viewportRevision, layoutRevision, surfaces):
            try requireSession(sessionId)
            try compositor.set(
                viewportRevision: viewportRevision,
                layoutRevision: layoutRevision,
                surfaces: surfaces,
                track: picture
            )
            self.surfaces = surfaces
            return .done
        case .closeRuntime:
            await close(); return .done
        }
    }

    func cancelCommand(_ command: MediaBackendCommand) {
        switch command {
        case let .openSession(_, operationId, _),
             let .setTracks(_, operationId, _, _),
             let .requestConsent(
                 operationId,
                 _
             ):
            cancel(operationId)
        default: break
        }
    }

    func endedByHost() {
        let sessionId = sessionId
        authorityLost()
        if let sessionId { emit(.hostEnded(sessionId: sessionId)) }
    }

    func authorityLost() {
        let peers = stopSession()
        Task { for peer in peers.values {
            await peer.close()
        } }
    }

    func close() async {
        guard !closed else { return }
        closed = true
        await closeSession(); compositor.detach()
        for observer in notifications {
            NotificationCenter.default.removeObserver(observer)
        }
        notifications.removeAll()
    }
}
