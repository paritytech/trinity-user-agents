import Foundation
import os
import Testing
@testable import TrUAPIHost
import UIKit

struct TrUAPIWsBridgeTests {
    @Test(.timeLimit(.minutes(1)))
    func anOpenRenderDoesNotHoldAWorkerAfterTheLastConsumerLeaves() async throws {
        let bridge = StubHostBridge()
        let runtime = try TrUAPIHostRuntime(bridge: bridge, runtimeConfig: Self.makeHostRuntimeConfig())
        let product = try ProductId("shared.testnet")
        let chat = runtime.claimWorker(productId: product)
        let pocket = runtime.claimWorker(productId: product)
        let execution = try runtime.openProductExecution(
            bridge: bridge, configuration: ProductExecutionConfig(productId: product, executionKind: .worker)
        )
        defer { execution.close() }
        let endpoint = try execution.startWsBridge(bindPort: 0)
        let url = try #require(URL(string: "ws://127.0.0.1:\(endpoint.port)/?t=\(endpoint.token)"))
        let socket = URLSession.shared.webSocketTask(with: url)
        socket.resume()
        defer { socket.cancel(with: .normalClosure, reason: nil) }
        try await socket.send(.data(Self.featureSupportedRequestFrame()))
        _ = try await socket.receive()

        let stream = try execution.render(ProductRendererRenderRequest(context: .pocketCard(cardId: "front"), payload: Data()))
        withExtendedLifetime(stream) {
            pocket.release()
            #expect(bridge.workerTransitions.withLock { $0 } == [.start])
            chat.release()
            #expect(bridge.workerTransitions.withLock { $0 } == [.start, .stop])
        }
    }

    @Test(.timeLimit(.minutes(5)))
    func anInvalidUsernameTerminatesTheProfileStreamWithTheCoreDomainError() async throws {
        let runtime = try TrUAPIHostRuntime(
            bridge: StubHostBridge(),
            runtimeConfig: Self.makeHostRuntimeConfig()
        )
        defer { withExtendedLifetime(runtime) {} }
        do {
            for try await _ in runtime.resolvePublicProfile(
                username: "invalid username",
                options: .init(forceFresh: false, skipStale: false)
            ) {
                Issue.record("An invalid username must not produce a profile")
            }
            Issue.record("An invalid username must terminate the profile stream with an error")
        } catch let error as PublicProfileError {
            guard case .InvalidUsername = error else { throw error }
        }
    }

    /// The core raises a start marker as a runtime comes up, so a host log opens
    /// with proof that the channel carrying every later marker reaches Swift at
    /// all. It is raised below the core's console floor on purpose, so this also
    /// covers a host log that does not depend on the trace level.
    ///
    /// The core's sink is process-wide and tests here run in parallel, so a
    /// sibling building its own runtime can take it in the window before the
    /// marker is raised. A miss is retried; a sink that does not route misses
    /// every attempt.
    @Test(.timeLimit(.minutes(1)))
    func testStartingARuntimeReportsTheCoreLogChannel() throws {
        var lastSeen: [String] = []
        for _ in 0 ..< 8 {
            let bridge = StubHostBridge()
            let runtime = try TrUAPIHostRuntime(
                bridge: bridge,
                runtimeConfig: Self.makeHostRuntimeConfig()
            )
            let seen = withExtendedLifetime(runtime) { bridge.coreLogs }
            if seen.contains(where: { $0.hasPrefix("truapi.core.started") }) {
                return
            }
            lastSeen = seen
        }
        Issue.record("the core's start marker did not reach the host: \(lastSeen)")
    }

    @Test(.timeLimit(.minutes(1)))
    func testFeatureSupportedRoundTripOverWsBridge() async throws {
        let bridge = StubHostBridge()
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: Self.makeHostRuntimeConfig()
        )
        let execution = try runtime.openProductExecution(
            bridge: bridge,
            configuration: ProductExecutionConfig(
                productId: ProductId("test.testnet"),
                executionKind: .app
            )
        )

        let endpoint = try execution.startWsBridge(bindPort: 0)
        defer { execution.stopWsBridge() }

        let url = try #require(URL(string: "ws://127.0.0.1:\(endpoint.port)/?t=\(endpoint.token)"))
        let task = URLSession.shared.webSocketTask(with: url)
        task.resume()
        defer { task.cancel(with: .normalClosure, reason: nil) }

        try await task.send(.data(Self.featureSupportedRequestFrame()))
        let message = try await task.receive()

        guard case let .data(response) = message else {
            Issue.record("expected binary frame, got \(message)")
            return
        }
        // Frame tail: message_type=Response(0x01), then the payload's own
        // bytes, Result::Ok(0x00), V1(0x00), supported(0x01).
        #expect(response.suffix(4) == Data([0x01, 0x00, 0x00, 0x01]))
    }

    /// An iOS host must classify itself as `Ios` without the embedding app
    /// saying so, since the only way to reach this package is from an iOS app.
    @Test(.timeLimit(.minutes(1)))
    func testHostInfoReportsTheIosPlatform() async throws {
        let bridge = StubHostBridge()
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: Self.makeHostRuntimeConfig()
        )
        let execution = try runtime.openProductExecution(
            bridge: bridge,
            configuration: ProductExecutionConfig(
                productId: ProductId("test.testnet"),
                executionKind: .app
            )
        )

        let endpoint = try execution.startWsBridge(bindPort: 0)
        defer { execution.stopWsBridge() }

        let url = try #require(URL(string: "ws://127.0.0.1:\(endpoint.port)/?t=\(endpoint.token)"))
        let task = URLSession.shared.webSocketTask(with: url)
        task.resume()
        defer { task.cancel(with: .normalClosure, reason: nil) }

        try await task.send(.data(Self.hostInfoRequestFrame()))
        let message = try await task.receive()

        guard case let .data(response) = message else {
            Issue.record("expected binary frame, got \(message)")
            return
        }
        #expect(response.prefix(Self.hostInfoResponsePrefix.count) == Self.hostInfoResponsePrefix)
    }

    /// iOS reclaims a suspended app's listening socket while products keep
    /// the endpoint they were given, so returning to the foreground must
    /// rebind the listener on that same port.
    @Test(.timeLimit(.minutes(1)))
    func testReturningToTheForegroundRebindsTheBridgeOnItsPort() async throws {
        let bridge = StubHostBridge()
        let notifications = NotificationCenter()
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: Self.makeHostRuntimeConfig(),
            notificationCenter: notifications
        )
        let execution = try runtime.openProductExecution(
            bridge: bridge,
            configuration: ProductExecutionConfig(
                productId: ProductId("test.testnet"),
                executionKind: .app
            )
        )
        let endpoint = try execution.startWsBridge(bindPort: 0)
        defer { execution.stopWsBridge() }

        withExtendedLifetime(runtime) {
            notifications.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        }

        let rebound = "truapi.ws_bridge.relistened port=\(endpoint.port)"
        let deadline = Date().addingTimeInterval(5)
        while !bridge.coreEvents.contains(rebound), Date() < deadline {
            try await Task.sleep(for: .milliseconds(20))
        }
        #expect(bridge.coreEvents.contains(rebound))
        let url = try #require(URL(string: "ws://127.0.0.1:\(endpoint.port)/?t=\(endpoint.token)"))
        let task = URLSession.shared.webSocketTask(with: url)
        task.resume()
        defer { task.cancel(with: .normalClosure, reason: nil) }

        try await task.send(.data(Self.featureSupportedRequestFrame()))
        let message = try await task.receive()

        guard case let .data(response) = message else {
            Issue.record("expected binary frame, got \(message)")
            return
        }
        #expect(response.suffix(4) == Data([0x01, 0x00, 0x00, 0x01]))
    }
}

private extension TrUAPIWsBridgeTests {
    static func makeHostRuntimeConfig() throws -> HostRuntimeConfig {
        try HostRuntimeConfig(
            hostName: "truapi-host-tests",
            stack: previewnetStack(),
            databaseDirectory: temporaryDatabaseDirectory()
        )
    }

    // wire_table.rs: SYSTEM_FEATURE_SUPPORTED { trait_id: 1, method_id: 1 }.
    // Both bytes are load-bearing: a lone method byte is read as the trait and
    // routes into a different trait's method 0 rather than failing.
    static let featureSupportedDiscriminant = Data([0x01, 0x01])

    // wire_table.rs: SYSTEM_HOST_INFO { trait_id: 1, method_id: 3 }.
    static let hostInfoDiscriminant = Data([0x01, 0x03])

    static func hostInfoRequestFrame() -> Data {
        var frame = Data()
        frame.append(contentsOf: [0x0C]) // compact length 3
        frame.append("p:1".data(using: .utf8)!)
        frame.append(hostInfoDiscriminant) // from wire_table.rs
        // message_type=Request(0x00), then the payload: V1(0x00).
        frame.append(contentsOf: [0x00, 0x00])
        return frame
    }

    // The platform and host identity precede the core's variable protocol version.
    static var hostInfoResponsePrefix: Data {
        var prefix = Data([0x0C])
        prefix.append("p:1".data(using: .utf8)!)
        prefix.append(hostInfoDiscriminant)
        prefix.append(contentsOf: [0x01, 0x00, 0x00, 0x02, 0x44])
        prefix.append("truapi-host-tests".data(using: .utf8)!)
        prefix.append(contentsOf: [0x00])
        return prefix
    }

    static func featureSupportedRequestFrame() -> Data {
        var frame = Data()
        frame.append(contentsOf: [0x0C]) // compact length 3
        frame.append("p:1".data(using: .utf8)!)
        frame.append(featureSupportedDiscriminant) // from wire_table.rs
        // message_type=Request(0x00), then the payload: V1(0x00), Chain(0x00),
        // compact(32) (0x80).
        frame.append(contentsOf: [0x00, 0x00, 0x00, 0x80])
        frame.append(Data(repeating: 0, count: 32))
        return frame
    }
}

final class StubStorage: HostStorageBackend, @unchecked Sendable {
    private var store: [String: Data] = [:]

    func read(key: String) throws -> Data? { store[key] }
    func write(key: String, value: Data) throws { store[key] = value }
    func clear(key: String) throws { store[key] = nil }
}

final class StubCoreStorage: HostCoreStorageBackend, @unchecked Sendable {
    let storageIdentifier = UUID().uuidString
    private var store: [Data: Data] = [:]
    private let lock = NSLock()

    func keys() throws -> [Data] {
        lock.withLock { Array(store.keys) }
    }

    func read(key: Data) throws -> Data? {
        lock.withLock { store[key] }
    }

    func write(key: Data, value: Data) throws {
        lock.withLock { store[key] = value }
    }

    func clear(key: Data) throws {
        lock.withLock { store[key] = nil }
    }
}

/// The previewnet stack the preview build bundles: its config and descriptor
/// read from the repository's `stacks/`, so the core reads a real config and
/// verifies a real descriptor against its link.
///
/// The tests run on a simulator, which reads the host file system, so the
/// path comes from this file's location rather than a test bundle resource.
func previewnetStack() throws -> BundledStack {
    let stacks = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("../../../stacks")
        .standardizedFileURL
    return try BundledStack(
        config: Data(contentsOf: stacks.appendingPathComponent("preview.build.json")),
        descriptor: Data(contentsOf: stacks.appendingPathComponent("previewnet.json"))
    )
}

// Conforms to HostBridge rather than the generated HostCallbacks. Required
// storage enumeration and permission-change callbacks are explicit fixtures;
// optional host capabilities use the high-level protocol's defaults.
/// A fresh directory for one runtime's core database.
func temporaryDatabaseDirectory() throws -> String {
    let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    return directory.path
}

final class StubHostBridge: HostBridge, @unchecked Sendable {
    let workerTransitions = OSAllocatedUnfairLock(initialState: [WorkerTransition]())

    func requestWorkerTransition(productId _: ProductId, transition: WorkerTransition) {
        workerTransitions.withLock { $0.append(transition) }
    }

    let storage: HostStorageBackend = StubStorage()
    let coreStorage: HostCoreStorageBackend = StubCoreStorage()
    private let logLock = NSLock()
    private var logs: [String] = []
    private var events: [String] = []
    private let permissionLock = NSLock()
    private var remoteDecisions: [PermissionDecision]
    private var deviceDecisions: [PermissionDecision]
    private var deviceRequests: [HostDevicePermissionRequest] = []

    func permissionAuthorizationsChanged(productId: String) {
        logLock.withLock { logs.append("permissions changed \(productId)") }
    }

    init(remoteDecisions: [PermissionDecision] = [], deviceDecisions: [PermissionDecision] = []) {
        self.remoteDecisions = remoteDecisions
        self.deviceDecisions = deviceDecisions
    }

    var requestedDevicePermissions: [HostDevicePermissionRequest] {
        permissionLock.withLock { deviceRequests }
    }

    var coreLogs: [String] {
        logLock.withLock { logs }
    }

    var coreEvents: [String] {
        logLock.withLock { events }
    }

    func onCoreLog(marker: String, detail: String) {
        logLock.withLock { logs.append("\(marker) \(detail)") }
    }

    func onCoreEvent(marker: String, attributes: [CoreAttribute]) {
        let fields = attributes.map { "\($0.key)=\($0.value.testText)" }.joined(separator: " ")
        logLock.withLock { events.append("\(marker) \(fields)") }
    }

    private func nextDeviceDecision(request: HostDevicePermissionRequest) -> PermissionDecision {
        permissionLock.withLock {
            deviceRequests.append(request)
            return deviceDecisions.isEmpty ? .deny : deviceDecisions.removeFirst()
        }
    }

    private func nextRemoteDecision() -> PermissionDecision {
        permissionLock.withLock {
            remoteDecisions.isEmpty ? .deny : remoteDecisions.removeFirst()
        }
    }

    func navigateTo(url _: String) async throws {}
    func devicePermission(
        product _: ProductExecutionConfig,
        request: HostDevicePermissionRequest
    ) async throws -> PermissionDecision {
        nextDeviceDecision(request: request)
    }
    func remotePermission(
        product _: ProductExecutionConfig,
        request _: RemotePermission
    ) async throws -> PermissionDecision { nextRemoteDecision() }
    func featureSupported(request _: HostFeatureSupportedRequest) async throws -> Bool { true }
    func localStorageRead(key: String) throws -> Data? { try storage.read(key: key) }
    
    func localStorageWrite(key: String, value: Data) throws {
        try storage.write(key: key, value: value)
    }
    
    func localStorageClear(key: String) throws { try storage.clear(key: key) }
}

// Conforms to `ChatHostBridge`, so a new requirement without a default fails
// this job. The stub writes each member, also the members that have a default.
final class StubChatHostBridge: ChatHostBridge {
    func createRoom(
        roomId _: String,
        name _: String,
        icon _: String
    ) async throws -> ChatRoomRegistrationStatus { .new }

    func createRoom(
        roomId _: String,
        name _: String,
        icon _: ImageSource?,
        config _: ChatRoomConfig
    ) async throws -> ChatRoomRegistrationStatus { .new }

    func registerBot(
        botId _: String,
        name _: String,
        icon _: String
    ) async throws -> ChatBotRegistrationStatus { .new }

    func postMessage(roomId _: String, content _: ChatMessageContent, alt _: String?) async throws -> String {
        "message-id"
    }

    func setRoomFooter(roomId _: String, footer _: ChatRoomFooter) async throws {}

    func listRooms() async throws -> [ChatRoom] { [] }

    func room(roomId _: String) async throws -> ChatRoomState { .unknown }

    func setRoomMetadata(roomId _: String, metadata _: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome {
        .applied
    }

    func setRoomPreview(roomId _: String, preview _: ChatRoomPreview) async throws -> ChatRoomChangeOutcome {
        .applied
    }

    func deleteRoom(roomId _: String) async throws -> ChatRoomChangeOutcome { .applied }

    func updateFeed(
        roomId _: String,
        update _: ChatFeedUpdate,
        persist _: Bool
    ) async throws -> ChatFeedOutcome { .applied }
}

private extension CoreAttributeValue {
    /// What an attribute reads as in an expectation here.
    var testText: String {
        switch self {
        case let .text(value): value
        case let .count(value): String(value)
        case let .flag(value): String(value)
        }
    }
}
