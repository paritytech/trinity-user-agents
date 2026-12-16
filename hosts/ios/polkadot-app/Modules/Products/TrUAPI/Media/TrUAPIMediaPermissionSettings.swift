import Foundation
import Products
import SubstrateSdk
import TrUAPIHost

struct TrUAPIMediaPermissionSetting {
    let id: String
    let title: String
    let detail: String
    let request: PermissionAuthorizationRequest
    var status: PermissionAuthorizationStatus

    /// The grant older app versions kept in their own store, which answers the
    /// core's next question unless it is revoked too.
    var legacyPermission: ProductPermission? {
        switch request {
        case .device(.camera): .deviceCapability(.camera)
        case .device(.microphone): .deviceCapability(.microphone)
        default: nil
        }
    }
}

/// Uses core-owned typed requests and its admin API, never the legacy permission
/// repository or a host interpretation of SCALE storage values. A short-lived
/// execution permits managing persisted scopes even while the product is closed.
struct TrUAPIMediaPermissionSettings: Sendable {
    static let didChange = Notification.Name("HostMediaCanonicalPermissionChanged")
    let productId: ProductId

    func snapshot() async throws -> [TrUAPIMediaPermissionSetting] {
        let execution = try openExecution()
        defer { execution.close() }
        var requests: [PermissionAuthorizationRequest] = [.device(.microphone), .device(.camera)]
        requests.append(contentsOf: storedRequests())
        if let current = try? await execution.callingPermissionAuthorizationRequest() { requests.append(current) }
        var seen = Set<String>()
        var result: [TrUAPIMediaPermissionSetting] = []
        for request in requests {
            guard let display = display(request), seen.insert(display.id).inserted else { continue }
            let status = try await execution.permissionAuthorizationStatus(request: request)
            var detail = display.detail
            if case let .device(device) = request, NativeMediaBackend.devicePermissionStatus(device) == .denied {
                detail += "\n" + String(localized: .Products.appPermissionMediaBlockedBySystem)
            }
            result.append(TrUAPIMediaPermissionSetting(
                id: display.id,
                title: display.title,
                detail: detail,
                request: request,
                status: status
            ))
        }
        return result.sorted { $0.id < $1.id }
    }

    func set(_ setting: TrUAPIMediaPermissionSetting, allowed: Bool) async throws {
        guard display(setting.request) != nil else { throw NativeMediaError.BackendFailure }
        let execution = try openExecution()
        defer { execution.close() }
        // The trusted settings switch is already the user's intent; do not ask
        // for it twice. Turning it off restores Ask and fences active capture.
        let status: PermissionAuthorizationStatus = allowed ? .authorized : .notDetermined
        try await execution.setPermissionAuthorizationStatus(request: setting.request, status: status)
    }

    func revokeAll() async throws {
        let requests = storedRequests().filter { display($0) != nil }
        guard !requests.isEmpty else { return }
        let execution = try openExecution()
        defer { execution.close() }
        for request in requests {
            try await execution.setPermissionAuthorizationStatus(request: request, status: .notDetermined)
        }
    }

    private func storedRequests() -> [PermissionAuthorizationRequest] {
        TrUAPILocalStorage.createCoreLocalStorage().keys().compactMap { key in
            guard let encoded = try? Data(hexString: key),
                  let description = try? nativeDescribeCoreStorageKey(encoded: encoded),
                  description.productId == productId else { return nil }
            return description.permissionRequest
        }
    }

    private func openExecution() throws -> TrUAPIProductExecution {
        guard let provider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency() else {
            throw NativeMediaError.Closed
        }
        return try provider.sharedRuntime().openProductExecution(
            bridge: SettingsBridge(productId: productId),
            configuration: ProductExecutionConfig(productId: productId, executionKind: .app)
        )
    }

    private struct Display {
        let id: String
        let title: String
        let detail: String
    }

    private func display(_ request: PermissionAuthorizationRequest) -> Display? {
        switch request {
        case .device(.microphone):
            Display(
                id: "media:microphone",
                title: String(localized: .Products.appPermissionCapabilityMicrophone),
                detail: productId.rawValue
            )
        case .device(.camera):
            Display(
                id: "media:camera",
                title: String(localized: .Products.appPermissionCapabilityCamera),
                detail: productId.rawValue
            )
        case let .calling(network, account):
            Display(
                id: "media:calling:\(network.toHex()):\(account.toHex())",
                title: String(localized: .Products.appPermissionCallingTitle),
                detail: String(localized: .Products.permissionBodyCalling)
            )
        default: nil
        }
    }

    private final class SettingsBridge: HostBridge, @unchecked Sendable {
        let storage: HostStorageBackend
        let coreStorage: HostCoreStorageBackend
        init(productId: ProductId) {
            storage = ProductStorageBackend(storage: TrUAPILocalStorage.createProductLocalStorage(productId: productId))
            coreStorage = CoreStorageBackend(storage: TrUAPILocalStorage.createCoreLocalStorage())
        }

        func navigateTo(url _: String) async throws { throw NativeMediaError.Closed }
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
        func featureSupported(request _: HostFeatureSupportedRequest) async throws -> Bool { false }
    }
}
