import Foundation
import AVFoundation
import WebRTC
import TrUAPIHost

/// Expected failures never carry platform diagnostics across UniFFI.
enum NativeMediaFailure: Error {
    case cancelled
    case denied
    case domain(HostMediaError)

    var response: MediaBackendResponse {
        switch self {
        case .cancelled: .rejected(failure: .domain(error: .captureCancelled))
        case .denied: .rejected(failure: .denied)
        case let .domain(error): .rejected(failure: .domain(error: error))
        }
    }
}

final class NativeMediaVideoSource: NSObject, RTCVideoCapturerDelegate, @unchecked Sendable {
    let source: RTCVideoSource
    let track: RTCVideoTrack
    private let lock = NSLock()
    private var lastFrame: TimeInterval = 0
    private var stopped = false
    private let screen: Bool
    private var inputWidth: Int32 = 0
    private var inputHeight: Int32 = 0

    init(factory: RTCPeerConnectionFactory, screen: Bool) {
        self.screen = screen
        source = factory.videoSource(forScreenCast: screen)
        track = factory.videoTrack(with: source, trackId: UUID().uuidString)
        track.isEnabled = false
        super.init()
    }

    func capturer(_ capturer: RTCVideoCapturer, didCapture frame: RTCVideoFrame) {
        lock.lock()
        defer { lock.unlock() }
        guard !stopped else { return }
        if screen, frame.width > 0, frame.height > 0,
           frame.width != inputWidth || frame.height != inputHeight {
            inputWidth = frame.width; inputHeight = frame.height
            let longest = max(1_280, max(frame.width, frame.height))
            source.adaptOutputFormat(
                toWidth: max(2, frame.width * 1_280 / longest),
                height: max(2, frame.height * 1_280 / longest),
                fps: 15
            )
        }
        lastFrame = ProcessInfo.processInfo.systemUptime
        source.capturer(capturer, didCapture: frame)
    }

    var state: MediaTrackState {
        lock.lock(); defer { lock.unlock() }
        if stopped { return .off }
        if lastFrame == 0 { return .starting }
        return ProcessInfo.processInfo.systemUptime - lastFrame < 3 ? .live : .interrupted
    }

    func stop() {
        lock.lock(); defer { lock.unlock() }
        stopped = true; lastFrame = 0; track.isEnabled = false
    }
}

@MainActor
final class NativeMediaCamera {
    /// Runs the capturer on the device closest to the preference and returns the kind that runs.
    typealias StartCapture = @MainActor (RTCCameraVideoCapturer, MediaCameraKind?) async throws -> MediaCameraKind

    let video: NativeMediaVideoSource
    let capturer: RTCCameraVideoCapturer
    private(set) var kind: MediaCameraKind = .other
    private let startCapture: StartCapture
    private var stopped = false

    init(factory: RTCPeerConnectionFactory, startCapture: @escaping StartCapture = NativeMediaCamera.startDevice) {
        self.startCapture = startCapture
        video = NativeMediaVideoSource(factory: factory, screen: false)
        capturer = RTCCameraVideoCapturer(delegate: video)
    }

    func start(preference: MediaCameraKind?) async throws {
        kind = try await startCapture(capturer, preference)
        guard !stopped else { stop(); throw NativeMediaFailure.cancelled }
    }

    /// Switches the device behind the same track. A failed switch returns to the camera it had.
    func select(_ preference: MediaCameraKind) async throws {
        let previous = kind
        guard !stopped, preference != previous else { return }
        do {
            kind = try await startCapture(capturer, preference)
        } catch {
            if !stopped { _ = try? await startCapture(capturer, previous) }
            if stopped { stop() }
            throw error
        }
        guard !stopped else { stop(); throw NativeMediaFailure.cancelled }
    }

    func stop() {
        stopped = true
        video.stop()
        capturer.stopCapture(completionHandler: {})
    }

    static func startDevice(
        _ capturer: RTCCameraVideoCapturer,
        _ preference: MediaCameraKind?
    ) async throws -> MediaCameraKind {
        guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else { throw NativeMediaFailure.denied }
        let devices = RTCCameraVideoCapturer.captureDevices()
        let position: AVCaptureDevice.Position = preference == .rear ? .back : .front
        guard let device = devices.first(where: { $0.position == position }) ?? devices.first else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        let preferences = VideoCapturePreferences(maxWidth: 640, maxHeight: 480, maxFps: 24)
        guard let selection = VideoCaptureStrategy(preferences: preferences).deriveParams(for: device) else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        do {
            try await capturer.startCapture(with: device, format: selection.format, fps: selection.fps)
        } catch {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        // The capturer reports success even when the session refused the new device.
        guard let running = capturer.captureSession.inputs.lazy.compactMap({ $0 as? AVCaptureDeviceInput }).first else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        switch running.device.position {
        case .front: return .front
        case .back: return .rear
        default: return .other
        }
    }
}

@MainActor
final class NativeMediaScreen {
    let video: NativeMediaVideoSource
    private let capturer: RTCVideoCapturer
    private let mailbox: MediaBroadcastMailbox
    private let generation = Int64.random(in: 1 ... Int64.max)
    private var task: Task<Void, Never>?
    private var stopped = false
    var onStop: (() -> Void)?

    init(factory: RTCPeerConnectionFactory) throws {
        video = NativeMediaVideoSource(factory: factory, screen: true)
        capturer = RTCVideoCapturer(delegate: video)
        mailbox = try MediaBroadcastMailbox(create: true)
    }

    func start(presentation: NativeMediaPresentation) async throws {
        try mailbox.prepare(generation: generation)
        do {
            try presentation.showScreenPicker()
            let deadline = Date().addingTimeInterval(120)
            while try mailbox.status(generation: generation) != 2 {
                guard !stopped, Date() < deadline else { throw NativeMediaFailure.cancelled }
                try await Task.sleep(for: .milliseconds(50))
            }
            guard !stopped else { throw NativeMediaFailure.cancelled }
            presentation.dismissPicker()
            task = Task.detached { [weak self, mailbox, generation, video, capturer] in
                var sequence: Int64 = 0
                do {
                    while !Task.isCancelled {
                        try mailbox.heartbeat(generation: generation)
                        if let frame = try mailbox.frame(
                            after: sequence,
                            generation: generation
                        ) {
                            sequence = frame.sequence
                            video.capturer(
                                capturer,
                                didCapture: RTCVideoFrame(
                                    buffer: RTCCVPixelBuffer(pixelBuffer: frame.buffer),
                                    rotation: RTCVideoRotation(rawValue: Int(frame.rotation)) ?? ._0,
                                    timeStampNs: frame.timestampNs
                                )
                            )
                        }
                        try await Task.sleep(for: .milliseconds(40))
                    }
                } catch {
                    await self?.broadcastEnded()
                }
            }
        } catch {
            stop(); presentation.dismissPicker()
            if let failure = error as? NativeMediaFailure { throw failure }
            throw NativeMediaFailure.cancelled
        }
    }

    deinit { task?.cancel() }

    func stop() {
        stopped = true; task?.cancel(); task = nil
        video.stop(); mailbox.stop(generation: generation)
    }

    private func broadcastEnded() {
        guard !stopped else { return }
        stop(); onStop?()
    }
}

@MainActor
final class NativeMediaCapture {
    let intent: MediaLocalTracks
    private let audio: NativeMediaAudioDevice
    var microphone: RTCAudioTrack?
    var camera: NativeMediaCamera?
    var screen: NativeMediaScreen?

    init(intent: MediaLocalTracks, audio: NativeMediaAudioDevice) { self.intent = intent; self.audio = audio }

    var tracks: [RTCMediaStreamTrack?] { [microphone, camera?.video.track, screen?.video.track] }

    static func authorize(_ media: AVMediaType) async -> Bool {
        if AVCaptureDevice.authorizationStatus(for: media) == .notDetermined {
            _ = await AVCaptureDevice.requestAccess(for: media)
        }
        return AVCaptureDevice.authorizationStatus(for: media) == .authorized
    }

    func setEnabled(_ enabled: Bool) { for track in tracks {
        track?.isEnabled = enabled
    } }

    func stop(except other: NativeMediaCapture? = nil) {
        if microphone !== other?.microphone { microphone?.isEnabled = false }
        if camera !== other?.camera { camera?.stop() }
        if screen !== other?.screen { screen?.stop() }
        microphone = nil; camera = nil; screen = nil
    }

    func state(interrupted: Bool) -> MediaLocalState {
        let route = interrupted || audio.hasFailed ? nil : AVAudioSession.sharedInstance().currentRoute.outputs.first?
            .portType
        let audioRoute: MediaAudioRoute? =
            switch route {
            case .builtInReceiver: .earpiece
            case .builtInSpeaker: .speaker
            case .headphones,
                 .bluetoothA2DP,
                 .bluetoothHFP,
                 .bluetoothLE: .headset
            case nil: nil
            default: .other
            }
        let microphoneState: MediaTrackState =
            if microphone == nil {
                .off
            } else if interrupted || audio.hasFailed || audio.isMuted || AVAudioApplication.shared
                .recordPermission != .granted {
                .interrupted
            } else if audio.microphoneIsLive {
                .live
            } else {
                audio.hasRecordedInput ? .interrupted : .starting
            }
        return MediaLocalState(
            microphone: microphoneState,
            camera: camera?.video.state ?? .off,
            screen: screen?.video.state ?? .off,
            cameraKind: camera?.kind,
            audioRoute: audioRoute
        )
    }
}
