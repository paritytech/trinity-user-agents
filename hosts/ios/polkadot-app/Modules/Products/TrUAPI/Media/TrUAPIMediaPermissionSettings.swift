import Foundation
import Products
import SubstrateSdk
import TrUAPIHost

struct TrUAPIMediaPermissionSetting {
    let id: String
    let title: String
    let detail: String
    let request: PermissionAuthorizationRequest
    let status: PermissionAuthorizationStatus
}

/// Uses core-owned typed requests and its admin API, never the legacy permission
/// repository or a host interpretation of SCALE storage values. A short-lived
/// execution permits managing persisted scopes even while the product is closed.
struct TrUAPIMediaPermissionSettings: Sendable {
    let productId: ProductId

    func snapshot() async throws -> [TrUAPIMediaPermissionSetting] {
        let runtime = try sharedRuntime()
        let execution = try openExecution(runtime)
        defer { execution.close() }
        var requests: [PermissionAuthorizationRequest] = [.device(.microphone), .device(.camera)]
        requests.append(contentsOf: try await runtime.permissionAuthorizations(productId: productId).map(\.request))
        let current = try? await execution.callingPermissionAuthorizationRequest()
        if let current { requests.append(current) }
        var seen = Set<String>()
        var result: [TrUAPIMediaPermissionSetting] = []
        for request in requests {
            guard let display = display(request), seen.insert(display.id).inserted else { continue }
            let status = try await execution.permissionAuthorizationStatus(request: request)
            if case .calling = request, request != current, status != .authorized { continue }
            var detail = request == current ? "This account" : display.detail
            if case let .device(device) = request, NativeMediaBackend.devicePermissionStatus(device) == .denied {
                detail += "\niOS access is blocked. Enable it in system Settings."
            }
            result.append(TrUAPIMediaPermissionSetting(id: display.id, title: display.title,
                detail: detail, request: request, status: status))
        }
        return result.sorted { $0.id < $1.id }
    }

    func set(_ setting: TrUAPIMediaPermissionSetting, allowed: Bool) async throws {
        guard display(setting.request) != nil else { throw NativeMediaError.BackendFailure }
        let runtime = try sharedRuntime()
        let execution = try openExecution(runtime)
        defer { execution.close() }
        let status: PermissionAuthorizationStatus
        let revision = try runtime.permissionAuthorizationRevision(productId: productId)
        if allowed {
            if case .calling = setting.request {
                guard try await execution.callingPermissionAuthorizationRequest() == setting.request else {
                    throw NativeMediaError.Closed
                }
            }
            let presentation = NativeMediaPresentation(productId: productId.rawValue)
            do {
                let granted = try await withTaskCancellationHandler {
                    switch setting.request {
                    case .calling:
                        return try await presentation.confirmCalling()
                    case .device(.microphone):
                        return try await presentation.confirm(title: "Allow microphone?",
                            detail: "Allow \(productId) to use your microphone for calls?")
                    case .device(.camera):
                        return try await presentation.confirm(title: "Allow camera?",
                            detail: "Allow \(productId) to use your camera for calls?")
                    default: throw NativeMediaError.BackendFailure
                    }
                } onCancel: {
                    Task { @MainActor in presentation.cancelPrompt() }
                }
                await presentation.close()
                status = granted ? .authorized : .denied
            } catch {
                await presentation.close()
                throw error
            }
        } else {
            // Turning off a remembered grant restores Ask, matching the existing
            // settings revoke action. The core atomically fences active capture.
            status = .notDetermined
        }
        try Task.checkCancellation()
        if allowed, case .calling = setting.request {
            guard try await execution.callingPermissionAuthorizationRequest() == setting.request else {
                throw NativeMediaError.Closed
            }
        }
        guard try await runtime.setPermissionAuthorizationStatusIfCurrent(
            productId: productId, request: setting.request, status: status, revision: revision
        ) else {
            throw NativeMediaError.Closed
        }
    }

    private func sharedRuntime() throws -> TrUAPIHostRuntime {
        guard let provider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency() else {
            throw NativeMediaError.Closed
        }
        return try provider.sharedRuntime()
    }

    private func openExecution(_ runtime: TrUAPIHostRuntime) throws -> TrUAPIProductExecution {
        try runtime.openProductExecution(
            bridge: SettingsBridge(productId: productId),
            configuration: ProductExecutionConfig(productId: productId, executionKind: .app)
        )
    }

    private func display(_ request: PermissionAuthorizationRequest) -> (id: String, title: String, detail: String)? {
        switch request {
        case .device(.microphone):
            return ("media:microphone", "Microphone", "For calls")
        case .device(.camera):
            return ("media:camera", "Camera", "For calls")
        case let .calling(network, account):
            return ("media:calling:\(network.toHex()):\(account.toHex())", "Calling",
                "A previous calling account")
        default: return nil
        }
    }

    private final class SettingsBridge: HostBridge, @unchecked Sendable {
        let storage: HostStorageBackend
        let coreStorage: HostCoreStorageBackend
        init(productId: ProductId) {
            storage = ProductStorageBackend(storage: TrUAPILocalStorage.createProductLocalStorage(productId: productId))
            coreStorage = CoreStorageBackend(storage: TrUAPILocalStorage.createCoreLocalStorage())
        }
        func navigateTo(url: String) async throws { throw NativeMediaError.Closed }
        func devicePermission(
            product _: ProductExecutionConfig,
            request _: HostDevicePermissionRequest
        ) async throws -> TrUAPIPermissionDecision { .deny }
        func devicePermissionStatus(request: HostDevicePermissionRequest) async throws -> DevicePermissionStatus {
            NativeMediaBackend.devicePermissionStatus(request)
        }
        func remotePermission(
            product _: ProductExecutionConfig,
            request _: RemotePermission
        ) async throws -> TrUAPIPermissionDecision { .deny }
        func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool { false }
    }
}
