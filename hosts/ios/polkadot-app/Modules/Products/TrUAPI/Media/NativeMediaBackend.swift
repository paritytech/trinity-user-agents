import Foundation
import UIKit
import WebKit
import AVFoundation
import WebRTC
import TrUAPIHost
import Products

/// Retained by one Rust product execution, App or Worker.
///
/// Each connection the product opens, such as the one after a page reload, is a
/// runtime of its own, so closing one leaves the next able to call.
final class NativeMediaBackend: NativeMediaCallbacks, @unchecked Sendable {
    static let permissionRevokedNotification = Notification.Name("HostMediaProductPermissionRevoked")
    let productId: ProductId
    private let lock = NSLock()
    private var sinks: [UInt64: NativeMediaEventSink] = [:]
    private var closedRuntimes: Set<UInt64> = []
    private var closed = false
    @MainActor private var runtimes: [UInt64: NativeMediaRuntime] = [:]
    @MainActor private weak var webView: WKWebView?
    @MainActor private var isEngineAlive: (@Sendable () async -> Bool)?
    @MainActor private var engineObservation: Task<Void, Never>?

    init(productId: ProductId) { self.productId = productId }

    static func devicePermissionStatus(_ request: HostDevicePermissionRequest) -> DevicePermissionStatus {
        let media: AVMediaType
        switch request {
        case .camera: media = .video
        case .microphone: media = .audio
        default: return .notApplicable
        }
        return DevicePermissionStatus(OSPermissionStatus(mediaStatus: AVCaptureDevice.authorizationStatus(for: media)))
    }

    static func notifyPermissionRevoked(_ permission: MediaRevokedPermission, productId: String) {
        NotificationCenter.default.post(
            name: permissionRevokedNotification,
            object: nil,
            userInfo: ["productId": productId, "permission": permission]
        )
    }

    func capabilities(product: ProductContext) async throws -> MediaBackendCapabilities {
        try validate(product)
        let supported = await NativeMediaPresentation.available
        return MediaBackendCapabilities(
            supported: supported,
            maxSessions: supported ? 1 : 0,
            maxRemoteParticipants: supported ? 5 : 0,
            maxSurfacesPerSession: supported ? 12 : 0
        )
    }

    func subscribe(product: ProductContext, runtimeId: UInt64, eventSink: NativeMediaEventSink) throws {
        try validate(product)
        try lock.withLock {
            guard isOpen(runtimeId) else { throw NativeMediaError.Closed }
            sinks[runtimeId] = eventSink
        }
        Task { @MainActor [weak self] in
            guard let self, let runtime = try? runtime(runtimeId) else { return }
            publish(.viewportChanged(viewport: runtime.compositor.viewport), from: runtimeId)
        }
    }

    func unsubscribe(runtimeId: UInt64) {
        Task { await closeRuntime(runtimeId) }
    }

    func command(
        product: ProductContext,
        runtimeId: UInt64,
        command: MediaBackendCommand
    ) async throws -> MediaBackendResponse {
        if case .closeRuntime = command {
            await closeRuntime(runtimeId)
            return .done
        }
        try validate(product)
        do {
            return try await withTaskCancellationHandler {
                try await runtime(runtimeId).command(command)
            } onCancel: {
                Task { @MainActor [weak self] in self?.runtimes[runtimeId]?.cancelCommand(command) }
            }
        } catch let failure as NativeMediaFailure {
            return failure.response
        } catch is CancellationError {
            return NativeMediaFailure.cancelled.response
        } catch {
            throw NativeMediaError.BackendFailure
        }
    }

    @MainActor func attach(_ webView: WKWebView) {
        self.webView = webView
        for runtime in runtimes.values {
            runtime.compositor.attach(webView)
        }
    }

    @MainActor func watchEngine(isAlive: @escaping @Sendable () async -> Bool) {
        isEngineAlive = isAlive
        if !runtimes.isEmpty { observeEngine() }
    }

    func close() async {
        lock.withLock {
            closed = true
            sinks.removeAll()
        }
        for runtime in await takeRuntimes() {
            await runtime.close()
        }
    }

    func authorityLost() {
        Task { @MainActor [weak self] in
            self?.runtimes.values.forEach { $0.authorityLost() }
        }
    }
}

private extension NativeMediaBackend {
    var isClosed: Bool { lock.withLock { closed } }

    /// Call with `lock` held.
    func isOpen(_ runtimeId: UInt64) -> Bool { !closed && !closedRuntimes.contains(runtimeId) }

    func validate(_ product: ProductContext) throws {
        guard !isClosed, product.productId == productId,
              product.executionKind == .app || product.executionKind == .worker else {
            throw NativeMediaError.Closed
        }
    }

    @MainActor func runtime(_ runtimeId: UInt64) throws -> NativeMediaRuntime {
        guard lock.withLock({ isOpen(runtimeId) }) else { throw NativeMediaError.Closed }
        if let runtime = runtimes[runtimeId] { return runtime }
        let runtime = NativeMediaRuntime(productId: productId.rawValue) { [weak self] event in
            self?.publish(event, from: runtimeId)
        }
        runtimes[runtimeId] = runtime
        if engineObservation == nil { observeEngine() }
        if let webView { runtime.compositor.attach(webView) }
        return runtime
    }

    @MainActor func observeEngine() {
        guard !isClosed, let isEngineAlive else { return }
        engineObservation?.cancel()
        engineObservation = Task { [weak self] in
            while !Task.isCancelled {
                guard await isEngineAlive() else { await self?.close(); return }
                do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
            }
        }
    }

    @MainActor func takeRuntimes() -> [NativeMediaRuntime] {
        engineObservation?.cancel()
        engineObservation = nil
        defer { runtimes.removeAll() }
        return Array(runtimes.values)
    }

    @MainActor func closeRuntime(_ runtimeId: UInt64) async {
        lock.withLock {
            closedRuntimes.insert(runtimeId)
            sinks[runtimeId] = nil
        }
        await runtimes.removeValue(forKey: runtimeId)?.close()
    }

    func publish(_ event: MediaBackendEvent, from runtimeId: UInt64) {
        guard let sink = lock.withLock({ closed ? nil : sinks[runtimeId] }) else { return }
        do {
            try sink.publish(event: event)
        } catch {
            Task { await closeRuntime(runtimeId) }
        }
    }
}
