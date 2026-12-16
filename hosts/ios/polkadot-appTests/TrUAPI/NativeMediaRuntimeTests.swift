import AVFoundation
import Foundation
import Testing
import TrUAPIHost
import WebRTC
@testable import polkadot_app

/// Serialized because one runtime at a time may own capture in the process.
@MainActor
@Suite("Native media runtime", .serialized, .timeLimit(.minutes(1)))
struct NativeMediaRuntimeTests {
    private static let session = Data([1])
    private static let participant = Data([2])
    private static let operation = Data([3])

    @Test func participantJoinsWhilePermissionPromptIsOpen() async throws {
        // Given
        let prompt = Gate()
        let runtime = makeRuntime(authorizeCapture: { _ in await prompt.wait(); return false })
        openSession(on: runtime)
        let preparation = Task { try await runtime.command(setTracks(microphone: true)) }
        await prompt.waitUntilReached()

        // When
        let response = try await runtime.command(createPeer)

        // Then
        #expect(response == .done)
        #expect(runtime.peers.keys.contains(Self.participant))
        prompt.open()
        await #expect(throws: NativeMediaFailure.self) { try await preparation.value }
        await runtime.close()
    }

    @Test func removedParticipantGetsNoConnection() async throws {
        // Given
        let ahead = Gate()
        let runtime = makeRuntime()
        openSession(on: runtime)
        let commit = Task { await runtime.senderMutations.run { await ahead.wait() } }
        await ahead.waitUntilReached()
        let join = Task { try await runtime.command(createPeer) }
        await configuration.made.waitUntilReached()

        // When
        _ = try await runtime.command(.removePeer(sessionId: Self.session, participantId: Self.participant))
        ahead.open()

        // Then
        await #expect(throws: NativeMediaFailure.self) { try await join.value }
        #expect(runtime.peers.isEmpty)
        await commit.value
        await runtime.close()
    }

    @Test func interruptionBeforeTheCallDoesNotSilenceIt() async throws {
        // Given
        let prompt = Gate()
        let runtime = makeRuntime(authorizeCapture: { _ in await prompt.wait(); return false })
        NotificationCenter.default.post(
            name: AVAudioSession.interruptionNotification,
            object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue]
        )
        #expect(runtime.audioInterrupted)

        // When
        let opening = Task {
            try await runtime.command(.openSession(
                sessionId: Self.session,
                operationId: Self.operation,
                tracks: tracks(microphone: true)
            ))
        }
        await prompt.waitUntilReached()

        // Then
        #expect(!runtime.audioInterrupted)
        prompt.open()
        await #expect(throws: NativeMediaFailure.self) { try await opening.value }
        await runtime.close()
    }

    @Test func callOpensBeforeAnyoneJoins() async throws {
        // Given
        let runtime = makeRuntime()
        _ = try await runtime.command(.openSession(
            sessionId: Self.session,
            operationId: Self.operation,
            tracks: tracks()
        ))
        skipAudioHardware(of: runtime)

        // When
        let response = try? await runtime.command(.commitOperation(operationId: Self.operation))

        // Then
        #expect(response != nil)
        #expect(runtime.sessionId == Self.session)
        await runtime.close()
    }

    @Test func committedPreferenceSwitchesTheRunningCamera() async throws {
        // Given
        let runtime = makeRuntime()
        let device = FakeCameraDevice()
        _ = try await openSession(on: runtime, camera: device)
        _ = try await runtime.command(setTracks(camera: .rear))

        // When
        let response = try? await runtime.command(.commitOperation(operationId: Self.operation))

        // Then
        #expect(response?.cameraKind == .rear)
        #expect(device.started == [.front, .rear])
        await runtime.close()
    }

    @Test func cancelledSwitchReturnsToTheCameraThatWasOn() async throws {
        // Given
        let runtime = makeRuntime()
        let device = FakeCameraDevice()
        let camera = try await openSession(on: runtime, camera: device)
        _ = try await runtime.command(setTracks(camera: .rear))
        device.onStart = { runtime.cancel(Self.operation) }

        // When
        await #expect(throws: NativeMediaFailure.self) {
            try await runtime.command(.commitOperation(operationId: Self.operation))
        }

        // Then
        #expect(device.started == [.front, .rear, .front])
        #expect(camera.kind == .front)
        #expect(runtime.capture?.camera === camera)
        await runtime.close()
    }

    @Test func refusedSwitchRestartsTheCameraThatWasOn() async throws {
        // Given
        let device = FakeCameraDevice()
        let camera = NativeMediaCamera(factory: RTCPeerConnectionFactory(), startCapture: device.start)
        try await camera.start(preference: .front)
        device.refused = .rear

        // When
        await #expect(throws: NativeMediaFailure.self) { try await camera.select(.rear) }

        // Then
        #expect(device.started == [.front, .rear, .front])
        #expect(camera.kind == .front)
        camera.stop()
    }

    @Test func engineIsWatchedOnlyOnceAProductUsesCalls() async throws {
        // Given
        let productId = try ProductId("media.dot")
        let product = ProductContext(productId: productId, executionKind: .app)
        let backend = NativeMediaBackend(productId: productId)
        let checked = Gate()
        backend.watchEngine { await checked.reach(); return false }

        // When
        let response = try await backend.command(
            product: product,
            runtimeId: 1,
            command: .cancelOperation(operationId: Self.operation)
        )

        // Then
        #expect(response == .done)
        await checked.waitUntilReached()
        await backend.close()
    }

    private let configuration = DirectConfiguration()
}

private extension NativeMediaRuntimeTests {
    var createPeer: MediaBackendCommand {
        .createPeer(sessionId: Self.session, participantId: Self.participant, offerer: false)
    }

    func makeRuntime(
        authorizeCapture: @escaping (AVMediaType) async -> Bool = { _ in true }
    ) -> NativeMediaRuntime {
        NativeMediaRuntime(
            productId: "media.dot",
            configuration: configuration,
            authorizeCapture: authorizeCapture,
            logger: MockLogger(),
            emit: { _ in }
        )
    }

    func openSession(on runtime: NativeMediaRuntime) {
        runtime.sessionId = Self.session
        runtime.capture = NativeMediaCapture(intent: tracks(), audio: runtime.audioDevice)
    }

    func openSession(
        on runtime: NativeMediaRuntime,
        camera device: FakeCameraDevice
    ) async throws -> NativeMediaCamera {
        let camera = NativeMediaCamera(factory: runtime.factory, startCapture: device.start)
        try await camera.start(preference: .front)
        runtime.sessionId = Self.session
        let capture = NativeMediaCapture(intent: tracks(camera: .front), audio: runtime.audioDevice)
        capture.camera = camera
        runtime.capture = capture
        skipAudioHardware(of: runtime)
        return camera
    }

    /// An interrupted call commits without starting the audio hardware, which a simulator may lack.
    func skipAudioHardware(of runtime: NativeMediaRuntime) {
        runtime.audioInterrupted = true
    }

    func setTracks(microphone: Bool = false, camera: MediaCameraKind? = nil) -> MediaBackendCommand {
        .setTracks(
            sessionId: Self.session,
            operationId: Self.operation,
            intentRevision: 1,
            tracks: tracks(microphone: microphone, camera: camera)
        )
    }

    func tracks(microphone: Bool = false, camera: MediaCameraKind? = nil) -> MediaLocalTracks {
        MediaLocalTracks(
            microphone: microphone,
            camera: camera != nil,
            screen: false,
            cameraPreference: camera,
            audioPreference: nil
        )
    }
}

private extension MediaBackendResponse {
    var cameraKind: MediaCameraKind? {
        guard case let .localState(state) = self else { return nil }
        return state.cameraKind
    }
}

private final class DirectConfiguration: WebRTCConfigMaking {
    let made = Gate()

    func makeConnectionConfiguration() async throws -> RTCConfiguration {
        await made.reach()
        let configuration = RTCConfiguration()
        configuration.sdpSemantics = .unifiedPlan
        return configuration
    }

    func makeDataChannelConfiguration() -> RTCDataChannelConfiguration { RTCDataChannelConfiguration() }
}

@MainActor
private final class FakeCameraDevice {
    private(set) var started: [MediaCameraKind?] = []
    var refused: MediaCameraKind?
    var onStart: (() -> Void)?

    func start(_: RTCCameraVideoCapturer, _ preference: MediaCameraKind?) async throws -> MediaCameraKind {
        started.append(preference)
        let callback = onStart
        onStart = nil
        callback?()
        guard let preference, preference != refused else { throw NativeMediaFailure.domain(.deviceUnavailable) }
        return preference
    }
}

@MainActor
private final class Gate {
    private let reached = AsyncStream<Void>.makeStream()
    private let opened = AsyncStream<Void>.makeStream()

    nonisolated init() {}

    func reach() { reached.continuation.yield(()) }
    func open() { opened.continuation.finish() }

    func waitUntilReached() async {
        for await _ in reached.stream {
            return
        }
    }

    func wait() async {
        reach()
        for await _ in opened.stream {}
    }
}
