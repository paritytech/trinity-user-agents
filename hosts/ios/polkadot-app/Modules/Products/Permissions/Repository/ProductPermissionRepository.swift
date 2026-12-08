import Foundation
import Operation_iOS
import Products
import SubstrateSdk
import TrUAPIHost

protocol ProductPermissionAuthority: Sendable {
    func permissionAuthorizationProducts() async throws -> [String]
    func permissionAuthorizations(productId: ProductId) async throws -> [PermissionAuthorizationEntry]
    func importPermissionAuthorizations(
        productId: ProductId,
        entries: [PermissionAuthorizationEntry]
    ) async throws -> [PermissionAuthorizationEntry]
    func setPermissionAuthorizationStatus(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus
    ) async throws
    func permissionAuthorizationRevision(productId: ProductId) throws -> UInt64
    func setPermissionAuthorizationStatusIfCurrent(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus,
        revision: UInt64
    ) async throws -> Bool
}

extension TrUAPIHostRuntime: ProductPermissionAuthority {}

extension Notification.Name {
    static let productPermissionAuthorizationsChanged = Notification.Name("ProductPermissionAuthorizationsChanged")
}

extension ProductId {
    /// Account access is shared by the product subtree on a single network.
    var permissionSubtreeKey: String {
        let labels = rawValue.split(separator: ".")
        guard labels.count > 1 else { return rawValue }
        return "\(labels[labels.count - 2]).\(labels[labels.count - 1])"
    }
}

final class ProductPermissionRepository: @unchecked Sendable {
    private let storageFacade: StorageFacadeProtocol
    private let mapper: AnyCoreDataMapper<ProductPermissionGrant, CDProductPermissionGrant>

    private let oneTimeLock = NSLock()
    private var oneTimeGrants: [String: UInt64] = [:]
    private let authority: @Sendable () throws -> any ProductPermissionAuthority

    init(
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        authority: @escaping @Sendable () throws -> any ProductPermissionAuthority = {
            guard let provider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency() else {
                throw ProductPermissionMappingError.runtimeUnavailable
            }
            return try provider.sharedRuntime()
        }
    ) {
        self.authority = authority
        self.storageFacade = storageFacade

        mapper = AnyCoreDataMapper(ProductPermissionGrantMapper())
    }
}

extension ProductPermissionRepository: ProductPermissionRepositoryProtocol {
    // MARK: - Persistent grants

    func getPermissionState(
        productId: ProductId,
        permission: ProductPermission
    ) async throws -> ProductPermissionState {
        let request = try permission.authorizationRequest()
        let legacy = try await legacyGrants(productId: productId)
        let entries = try await canonicalEntries(productId: productId, legacy: legacy)
        let status = entries.first { $0.request == request }?.status ?? .notDetermined
        if status == .denied { return .denied }
        if hasOneTimeGrant(
            for: ProductPermissionGrant.makeIdentifier(productId: productId, permission: permission),
            productId: productId
        ) { return .allowedOnce }
        return status == .authorized ? .allowedAlways : .notDetermined
    }

    func isAnyAlwaysGranted(
        productId: ProductId,
        typeName: String,
        keys: [String]
    ) async throws -> Bool {
        let grants = try await getAllByProduct(productId: productId)
        let permissions = try keys.map { key -> ProductPermission in
            guard let permission = ProductPermission.from(typeName: typeName, key: key) else {
                throw ProductPermissionMappingError.unsupported(typeName, key)
            }
            return try permission.canonicalPermission()
        }
        return grants.contains { $0.granted && permissions.contains($0.permission) }
    }

    func grant(productId: ProductId, permission: ProductPermission) async throws {
        try await authority().setPermissionAuthorizationStatus(
            productId: productId, request: permission.authorizationRequest(), status: .authorized
        )
    }

    func deny(productId: ProductId, permission: ProductPermission) async throws {
        try await authority().setPermissionAuthorizationStatus(
            productId: productId, request: permission.authorizationRequest(), status: .denied
        )
    }

    func revoke(productId: ProductId, permission: ProductPermission) async throws {
        // The core persists an explicit reset, so import cannot restore an old grant.
        try await authority().setPermissionAuthorizationStatus(
            productId: productId, request: permission.authorizationRequest(), status: .notDetermined
        )
    }

    func revoke(productId: ProductId, permissions: [ProductPermission]) async throws {
        for permission in permissions {
            try await revoke(productId: productId, permission: permission)
        }
    }

    func revokeAllByProduct(productId: ProductId) async throws {
        let runtime = try authority()
        let entries = try await runtime.permissionAuthorizations(productId: productId)
        for entry in entries {
            if case .calling = entry.request {
                try await runtime.setPermissionAuthorizationStatus(
                    productId: productId, request: entry.request, status: .notDetermined
                )
            }
        }
        let grants = try await getAllByProduct(productId: productId)
        try await revoke(productId: productId, permissions: grants.map(\.permission))
    }

    func settingsGrants(legacy: [ProductPermissionGrant]) async throws -> [ProductPermissionGrant] {
        let nativeIds = try await authority().permissionAuthorizationProducts()
        var productIds = Set(legacy.map(\.productId))
        // A historical bare label cannot select a product on a particular network.
        let concreteIds = nativeIds.filter { $0.contains(".") || $0 == "localhost" || $0.hasPrefix("localhost:") }
        productIds.formUnion(try concreteIds.map { try ProductId($0) })
        var grants: [ProductPermissionGrant] = []
        for productId in productIds.sorted(by: { $0.rawValue < $1.rawValue }) {
            grants.append(contentsOf: try await getAllByProduct(productId: productId))
        }
        return grants
    }

    func getAllByProduct(productId: ProductId) async throws -> [ProductPermissionGrant] {
        let legacy = try await legacyGrants(productId: productId)
        let entries = try await canonicalEntries(productId: productId, legacy: legacy)
        var grants: [ProductPermissionGrant] = []
        for entry in entries where entry.status != .notDetermined {
            for permission in try ProductPermission.fromAuthorization(entry.request) {
                grants.append(ProductPermissionGrant(
                    productId: productId,
                    permission: permission,
                    granted: entry.status == .authorized,
                    grantedAt: nil
                ))
            }
        }
        return grants
    }

    // MARK: - One-time grants

    func grantOneTime(productId: ProductId, permission: ProductPermission) {
        let key = ProductPermissionGrant.makeIdentifier(
            productId: productId,
            permission: permission
        )

        guard let revision = try? authority().permissionAuthorizationRevision(productId: productId) else { return }
        oneTimeLock.lock()
        defer { oneTimeLock.unlock() }
        oneTimeGrants[key] = revision
    }

    func consumeOneTimeGrant(productId: ProductId, permission: ProductPermission) -> Bool {
        let key = ProductPermissionGrant.makeIdentifier(
            productId: productId,
            permission: permission
        )

        guard let revision = try? authority().permissionAuthorizationRevision(productId: productId) else {
            return false
        }
        oneTimeLock.lock()
        defer { oneTimeLock.unlock() }
        return oneTimeGrants.removeValue(forKey: key) == revision
    }

    func promptPermissions(
        productId: ProductId,
        permissions: [ProductPermission],
        requester: ProductPermissionRequesting
    ) async throws -> Bool {
        let runtime = try authority()
        let revision = try runtime.permissionAuthorizationRevision(productId: productId)
        let decision: Products.PermissionDecision
        if permissions.count == 1, let permission = permissions.first {
            decision = await requester.prompt(productId: productId, permission: permission)
        } else {
            decision = await requester.promptBatched(productId: productId, permissions: permissions)
        }
        for permission in permissions {
            if decision != .allowOnce {
                guard try await runtime.setPermissionAuthorizationStatusIfCurrent(
                    productId: productId,
                    request: permission.authorizationRequest(),
                    status: decision == .allowAlways ? .authorized : .denied,
                    revision: revision
                ) else { return false }
            } else {
                guard try runtime.permissionAuthorizationRevision(productId: productId) == revision else {
                    return false
                }
                storeOneTime(productId: productId, permission: permission, revision: revision)
            }
        }
        return decision != .deny
    }
}

private extension ProductPermissionRepository {
    func hasOneTimeGrant(for key: String, productId: ProductId) -> Bool {
        guard let revision = try? authority().permissionAuthorizationRevision(productId: productId) else {
            return false
        }
        oneTimeLock.lock()
        defer { oneTimeLock.unlock() }

        return oneTimeGrants[key] == revision
    }

    func storeOneTime(productId: ProductId, permission: ProductPermission, revision: UInt64) {
        let key = ProductPermissionGrant.makeIdentifier(productId: productId, permission: permission)
        oneTimeLock.lock()
        defer { oneTimeLock.unlock() }
        oneTimeGrants[key] = revision
    }

    func legacyGrants(productId: ProductId) async throws -> [ProductPermissionGrant] {
        try await productRepository(for: productId).fetchAllOperation(with: .init()).asyncExecute()
    }

    func canonicalEntries(
        productId: ProductId,
        legacy: [ProductPermissionGrant]
    ) async throws -> [PermissionAuthorizationEntry] {
        let runtime = try authority()
        let entries = try legacy.map { grant in
            try PermissionAuthorizationEntry(
                request: grant.permission.authorizationRequest(), status: grant.granted ? .authorized : .denied
            )
        }
        if !entries.isEmpty {
            _ = try await runtime.importPermissionAuthorizations(productId: productId, entries: entries)
        }
        return try await runtime.permissionAuthorizations(productId: productId)
    }

    func productRepository(
        for productId: ProductId
    ) -> AnyDataProviderRepository<ProductPermissionGrant> {
        AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: .permissionGrant(productId: productId),
                sortDescriptors: [],
                mapper: mapper
            )
        )
    }
}

enum ProductPermissionMappingError: LocalizedError {
    case runtimeUnavailable
    case unsupported(String, String)
    case invalidDomain(String)

    var errorDescription: String? {
        switch self {
        case .runtimeUnavailable:
            "The native permission runtime is unavailable. Permissions have not been changed."
        case let .unsupported(type, key):
            "Cannot map stored permission \(type): \(key)."
        case let .invalidDomain(domain):
            "Cannot map stored network permission: \(domain)."
        }
    }
}

extension ProductPermission {
    func canonicalPermission() throws -> ProductPermission {
        switch self {
        case let .networkAccess(domain):
            return .networkAccess(domain: try Self.canonicalDomain(domain))
        case let .networkAccessBundle(domains):
            return .networkAccessBundle(domains: try Array(Set(domains.map { try Self.canonicalDomain($0) })).sorted())
        case let .accountAccess(target):
            let scope = target.permissionSubtreeKey
            return .accountAccess(targetProductId: scope == target.rawValue ? target : try ProductId(scope))
        default:
            return self
        }
    }

    func authorizationRequest() throws -> PermissionAuthorizationRequest {
        let permission = try canonicalPermission()
        switch permission {
        case let .deviceCapability(capability):
            return .device(capability.authorizationRequest)
        case let .accountAccess(target):
            return .accountAccess(targetProductId: target)
        case .userIdentityAccess:
            return .identityDisclosure
        case .chatAuthority:
            return .chatAuthority
        case .profileDisclosure:
            return .profileDisclosure
        case let .statementStoreAllowance(derivationIndex):
            return .statementStoreAllowance(derivationIndex: try derivationIndex.map(Self.authorizationSelector))
        case .networkAccess, .networkAccessBundle, .webRtcAccess,
             .chainSubmitAccess, .preimageSubmitAccess, .statementSubmitAccess,
             .jamPeersAccess, .balanceAccess, .nftPurseRead:
            return try permission.remoteAuthorizationRequest()
        }
    }

    private static func authorizationSelector(_ selector: ProductAccountSelector) throws -> TrUAPIHostDerivationIndex {
        switch selector {
        case let .index(index):
            return .index(index)
        case let .raw(bytes):
            guard bytes.count == 32 else {
                throw TrUAPIReviewMappingError.invalidDerivationIndexLength(bytes.count)
            }
            return .raw(bytes)
        }
    }

    private func remoteAuthorizationRequest() throws -> PermissionAuthorizationRequest {
        switch self {
        case let .networkAccess(domain):
            return .remote(.init(permission: .remote(domains: [domain])))
        case let .networkAccessBundle(domains):
            return .remote(.init(permission: .remote(domains: domains)))
        case .webRtcAccess:
            return .remote(.init(permission: .webRtc))
        case .chainSubmitAccess:
            return .remote(.init(permission: .chainSubmit))
        case .preimageSubmitAccess:
            return .remote(.init(permission: .preimageSubmit))
        case .statementSubmitAccess:
            return .remote(.init(permission: .statementSubmit))
        case let .jamPeersAccess(genesis):
            let bytes = try Data(hexString: genesis)
            guard bytes.count == 32 else {
                throw ProductPermissionMappingError.unsupported(typeName, genesis)
            }
            return .remote(.init(permission: .jamPeers(genesis: bytes)))
        case .balanceAccess:
            return .remote(.init(permission: .balanceAccess))
        case let .nftPurseRead(owner):
            return .remote(.init(permission: .nftPurseRead(owner: owner.map { .product($0) } ?? .root)))
        default:
            preconditionFailure("Expected a remote permission")
        }
    }

    static func fromAuthorization(_ request: PermissionAuthorizationRequest) throws -> [ProductPermission] {
        switch request {
        case let .device(device):
            return [.deviceCapability(device.deviceCapabilityType)]
        case let .remote(remote):
            if case let .remote(domains) = remote.permission, domains.count != 1 {
                return [try ProductPermission.networkAccessBundle(domains: domains).canonicalPermission()]
            }
            return try remote.permission.toDomainPermissions().map { try $0.canonicalPermission() }
        case .identityDisclosure:
            return [.userIdentityAccess]
        case .chatAuthority:
            return [.chatAuthority]
        case .profileDisclosure:
            return [.profileDisclosure]
        case let .statementStoreAllowance(derivationIndex):
            return [try .statementStoreAllowance(derivationIndex: derivationIndex?.toSelector())]
        case let .accountAccess(targetProductId):
            return [.accountAccess(targetProductId: targetProductId)]
        case .crossProductSignature, .calling, .automaticPreimageSubmit:
            return []
        }
    }

    private static func canonicalDomain(_ value: String) throws -> String {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed == "*" { return trimmed }
        let wildcard = trimmed.hasPrefix("*.")
        var host = wildcard ? String(trimmed.dropFirst(2)) : trimmed
        if host.hasSuffix(".") { host.removeLast() }
        guard !host.isEmpty, !host.contains("/"), !host.contains("@"),
              let url = URL(string: "https://\(host)"),
              let normalized = url.host, url.port == nil, url.query == nil, url.fragment == nil else {
            throw ProductPermissionMappingError.invalidDomain(value)
        }
        return (wildcard ? "*." : "") + normalized.lowercased()
    }
}

private extension DeviceCapabilityType {
    var authorizationRequest: HostDevicePermissionRequest {
        switch self {
        case .camera: .camera
        case .microphone: .microphone
        case .notifications: .notifications
        case .bluetooth: .bluetooth
        case .nfc: .nfc
        case .location: .location
        case .clipboard: .clipboard
        case .openUrl: .openUrl
        case .biometrics: .biometrics
        case .motion: .motion
        }
    }
}
