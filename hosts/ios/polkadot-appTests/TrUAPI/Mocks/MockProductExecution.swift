import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Test double for one product execution. Records ws-bridge lifecycle and
/// chain notify-backs; unused notify surfaces are inert.
final class MockProductExecution: WorkerExecution, TrUAPIProductExecutionProtocol, @unchecked Sendable {
    private(set) var startWsBridgeCallCount = 0
    private(set) var stopWsBridgeCallCount = 0
    private(set) var closeCallCount = 0
    private(set) var chainResponses: [(UInt32, String)] = []
    private(set) var chainClosed: [UInt32] = []
    private(set) var themeChanges: [HostThemeSubscribeItem] = []

    /// Status returned by `permissionAuthorizationStatus`; defaults to
    /// `.notDetermined` so existing tests are unaffected.
    var permissionStatus: PermissionAuthorizationStatus = .notDetermined
    private(set) var permissionRequests: [PermissionAuthorizationRequest] = []
    /// Answer returned by `authorizeDevicePermission`.
    var devicePermissionGranted = false
    private(set) var devicePermissionRequests: [HostDevicePermissionRequest] = []

    let roomChanges = AsyncStream<[ChatRoom]>.makeStream()
    let chatActions = AsyncStream<HostChatActionSubscribeItem>.makeStream()
    private(set) var publishedChatActions: [HostChatActionSubscribeItem] = []
    /// Errors thrown by successive `publishChatAction` calls, consumed in order;
    /// once empty the call succeeds.
    var chatActionErrors: [Error] = []
    private(set) var publishedRendererActions: [HostRendererActionSubscribeItem] = []
    /// Requests passed to `render`, in order, including ones that threw, so
    /// `renderRequests.count` is the call count the retry tests assert on.
    private(set) var renderRequests: [ProductRendererRenderRequest] = []
    private(set) var renders: [(observer: RendererObserver, cancellation: AsyncStream<Void>)] = []
    /// Errors thrown by successive `render` calls, consumed in order; once
    /// empty the call succeeds.
    var renderErrors: [Error] = []
    /// Nodes the render stream yields before finishing.
    var renderNodes: [RendererNode] = []
    /// Keeps the render stream open after those nodes, the way a live worker
    /// does.
    var keepsRenderStreamOpen = false

    private(set) var scriptRuns: [ProductWorkerScript] = []
    let scriptLaunch = RecordingWorkerLaunch()

    private let renderSignal: AsyncStream<Void>.Continuation
    private var renderSignals: AsyncStream<Void>.AsyncIterator
    private let themeSignal: AsyncStream<Void>.Continuation
    private var themeSignals: AsyncStream<Void>.AsyncIterator
    private let scriptSignal: AsyncStream<Void>.Continuation
    private var scriptSignals: AsyncStream<Void>.AsyncIterator

    init() {
        let (scripts, scriptContinuation) = AsyncStream.makeStream(of: Void.self)
        scriptSignal = scriptContinuation
        scriptSignals = scripts.makeAsyncIterator()
        let (renders, renderContinuation) = AsyncStream.makeStream(of: Void.self)
        let (themes, themeContinuation) = AsyncStream.makeStream(of: Void.self)
        renderSignal = renderContinuation
        renderSignals = renders.makeAsyncIterator()
        themeSignal = themeContinuation
        themeSignals = themes.makeAsyncIterator()
        super.init(noHandle: .init())
    }

    required init(unsafeFromHandle _: UInt64) { fatalError("Test execution") }

    /// Returns once a `render` call has happened that no earlier call to this method consumed.
    func awaitRenderRequest() async {
        _ = await renderSignals.next()
    }

    /// Returns once a theme notification has happened that no earlier call to this method consumed.
    func awaitThemeChange() async {
        _ = await themeSignals.next()
    }

    /// Returns once a `runProductWorker` call has happened that no earlier call to this method consumed.
    func awaitScriptRun() async {
        _ = await scriptSignals.next()
    }

    func runProductWorker(folder: String, entry: String) -> any WorkerLaunch {
        scriptRuns.append(ProductWorkerScript(folder: URL(fileURLWithPath: folder), entry: entry))
        scriptSignal.yield()
        return scriptLaunch
    }

    func startWsBridge(bindPort _: UInt16) throws -> WsBridgeEndpoint {
        startWsBridgeCallCount += 1
        return WsBridgeEndpoint(port: 0, token: "test")
    }

    func stopWsBridge() {
        stopWsBridgeCallCount += 1
    }

    func close() {
        closeCallCount += 1
    }

    override func publishChatAction(action: HostChatActionSubscribeItem) throws {
        if !chatActionErrors.isEmpty { throw chatActionErrors.removeFirst() }
        publishedChatActions.append(action)
        chatActions.continuation.yield(action)
    }

    override func render(
        request: ProductRendererRenderRequest,
        observer: RendererObserver
    ) throws -> NativeSubscription {
        renderRequests.append(request)
        if !renderErrors.isEmpty {
            renderSignal.yield()
            throw renderErrors.removeFirst()
        }

        let subscription = RenderSubscription(noHandle: .init())
        renders.append((observer, subscription.cancellation.stream))
        renderNodes.forEach { observer.onUpdate(node: $0) }
        if !keepsRenderStreamOpen { observer.onComplete() }
        renderSignal.yield()
        return subscription
    }

    func publishRendererAction(action: HostRendererActionSubscribeItem) throws {
        publishedRendererActions.append(action)
    }

    func permissionAuthorizationStatus(
        request: PermissionAuthorizationRequest
    ) async throws -> PermissionAuthorizationStatus {
        permissionRequests.append(request)
        return permissionStatus
    }

    func authorizeDevicePermission(_ request: HostDevicePermissionRequest) async throws -> Bool {
        devicePermissionRequests.append(request)
        return devicePermissionGranted
    }

    func setPermissionAuthorizationStatus(
        request _: PermissionAuthorizationRequest,
        status _: PermissionAuthorizationStatus
    ) throws {}

    func notifyThemeChanged(theme: HostThemeSubscribeItem) {
        themeChanges.append(theme)
        themeSignal.yield()
    }

    func notifyLocaleChanged(locale _: HostLocaleSubscribeItem) {}
    func notifyStorageChanged(key _: String, value _: Data?) {}
    func notifyPreimageChanged(key _: Data, value _: Data?) {}

    func notifyChainResponse(connectionId: UInt32, json: String) {
        chainResponses.append((connectionId, json))
    }

    func notifyChainClosed(connectionId: UInt32) {
        chainClosed.append(connectionId)
    }

    override func notifyChatRoomsChanged(rooms: [ChatRoom]) { roomChanges.continuation.yield(rooms) }

    func sessionChatIdentityKey() throws -> Data? {
        nil
    }
}

private final class RenderSubscription: NativeSubscription, @unchecked Sendable {
    let cancellation = AsyncStream<Void>.makeStream()

    override func cancel() { cancellation.continuation.yield() }
}

final class RecordingWorkerLaunch: WorkerLaunch, @unchecked Sendable {
    private(set) var stopCallCount = 0

    func stop() {
        stopCallCount += 1
    }
}
