import Foundation
import os
import FoundationExt
import TrUAPIHost
import Products
import ChainRegistry
import SubstrateSdk
import DesignSystem

/// Production `HostBridge` for one product execution: wires the rust core's
/// platform callbacks to app services and, once attached, notifies the
/// execution in place. Subclassable so modality-specific bridges (e.g.
/// ``RustChatExecutionBridge``) can layer extra callbacks on top.
/// Threading contract: async callbacks (navigateTo/devicePermission/
/// remotePermission/pushNotification/confirmUserAction/featureSupported/
/// lookupPreimage) are awaited by the core and may present UI; rust dropping
/// the future cancels the Swift task. Sync callbacks run inline on the
/// dispatcher thread and must return promptly.
class RustProductExecutionBridge: HostBridge, @unchecked Sendable {
    struct Dependencies {
        let productId: ProductId
        let permissionGuard: ProductPermissionGuarding
        let osPermissionAsker: OSPermissionAsking
        let notificationScheduler: ProductNotificationScheduling
        let gameReminders: ProductGameReminderScheduling?
        let reminderPermissionAsker: ReminderPermissionAsking
        let navigationRouter: ProductsNavigationRouting
        let chainRegistry: ChainRegistryProtocol
        let chainConnections: TrUAPIChainConnecting
        let productStorage: TrUAPILocalStoring
        let coreStorage: TrUAPILocalStoring
        let confirmationPresenter: TrUAPIConfirmationPresenting
        let chatFiles: NativeChatFilesHost
        let preimageCache: TrUAPIPreimageLookuping
        let hostProvider: ProductHostProviding
        let themeManager: ThemeManagerProtocol
        let logger: CoreEventLoggerProtocol
    }

    let storage: HostStorageBackend
    let coreStorage: HostCoreStorageBackend
    let media: NativeMediaBackend

    private let dependencies: Dependencies
    private weak var execution: TrUAPIProductExecutionProtocol?
    /// Weak because the face owns the runtime that retains this bridge.
    private weak var cardFace: (any ExpandedCardFaceShowing)?
    private let cachedTheme: OSAllocatedUnfairLock<HostThemeSubscribeItem>
    private var themeObservation: Task<Void, Never>?

    @MainActor
    init(dependencies: Dependencies, cardFace: (any ExpandedCardFaceShowing)? = nil) {
        self.dependencies = dependencies
        media = NativeMediaBackend(productId: dependencies.productId.rawValue)
        self.cardFace = cardFace
        storage = ProductStorageBackend(storage: dependencies.productStorage)
        coreStorage = CoreStorageBackend(storage: dependencies.coreStorage)
        cachedTheme = OSAllocatedUnfairLock(uncheckedState: dependencies.themeManager.theme.hostThemeSubscribeItem)
        observeTheme()
    }

    /// Attach the opened execution so callbacks can notify it in place.
    @MainActor
    func attach(_ execution: TrUAPIProductExecutionProtocol) {
        self.execution = execution
        dependencies.chainConnections.eventHandler = self
    }

    /// Stop the subscription on its actor before the execution is closed.
    @MainActor
    func detach() {
        themeObservation?.cancel()
        themeObservation = nil
        execution = nil
        dependencies.chainConnections.eventHandler = nil
    }

    deinit {
        themeObservation?.cancel()
    }

    func onCoreLog(marker: String, detail: String) {
        dependencies.logger.logCoreLine(marker: marker, detail: detail)
    }

    func onCoreEvent(marker: String, attributes: [CoreAttribute]) {
        dependencies.logger.logCoreEvent(marker: marker, attributes: attributes)
    }

    func navigateTo(url: String) async throws {
        if let destination = dependencies.hostProvider.page(navigationDestination: url) {
            try await dependencies.navigationRouter.navigateTo(destination: destination)
        } else if let parsed = URL(string: url) {
            try await dependencies.navigationRouter.openExternalURL(parsed)
        } else {
            throw HostNavigateToError.Unknown(reason: "invalid navigation url")
        }
    }

    func devicePermission(
        product _: ProductExecutionConfig,
        request: HostDevicePermissionRequest
    ) async throws -> TrUAPIPermissionDecision {
        try await dependencies.permissionGuard.requestDevicePermissionDecision(
            productId: dependencies.productId,
            capability: request.deviceCapabilityType
        ).hostDecision
    }

    func devicePermissionStatus(request: HostDevicePermissionRequest) async throws -> DevicePermissionStatus {
        switch request {
        case .camera,
             .microphone,
             .notifications:
            switch await dependencies.osPermissionAsker.checkPermission(for: request.deviceCapabilityType) {
            case .allowed: .granted
            case .denied: .denied
            case .notDetermined: .notDetermined
            }
        case .location:
            .notDetermined
        case .bluetooth,
             .nfc,
             .clipboard,
             .openUrl,
             .biometrics,
             .motion:
            .notApplicable
        }
    }

    func remotePermission(
        product _: ProductExecutionConfig,
        request: RemotePermission
    ) async throws -> TrUAPIPermissionDecision {
        // This host has no protected validator custody.
        if case .validator = request { return .deny }
        guard request != .calling, request != .webRtc else { return .deny }
        return try await dependencies.permissionGuard.requestPermissionsDecision(
            productId: dependencies.productId,
            permissions: request.toDomainPermissions()
        ).hostDecision
    }

    func pushNotification(request: HostPushNotificationRequest) async throws -> UInt32 {
        try await dependencies.notificationScheduler.schedule(
            productId: dependencies.productId,
            title: request.title,
            request: request.toScheduledNotificationRequest()
        )
    }

    func cancelNotification(id: UInt32) throws {
        Task { [dependencies] in
            do {
                try await dependencies.notificationScheduler.cancel(
                    productId: dependencies.productId,
                    notificationId: id
                )
            } catch {
                dependencies.logger.error("[truapi] cancel notification \(id) failed: \(error)")
            }
        }
    }

    func pickChatFiles(request: NativeChatFilePickRequest) async throws -> [NativeChatPickedFile] {
        guard request.productId == dependencies.productId.rawValue else { throw ChatFileFailure.unavailable }
        return try await dependencies.chatFiles.pickChatFiles(request: request)
    }

    func readChatFile(sourceId: String, offset: UInt64, length: UInt32) async throws -> Data {
        try await dependencies.chatFiles.readChatFile(sourceId: sourceId, offset: offset, length: length)
    }

    func releaseChatFile(sourceId: String) async throws {
        try await dependencies.chatFiles.releaseChatFile(sourceId: sourceId)
    }

    func beginChatFileExport(request: NativeChatFileExportRequest) async throws -> String? {
        guard request.productId == dependencies.productId.rawValue else { throw ChatFileFailure.unavailable }
        return try await dependencies.chatFiles.beginChatFileExport(request: request)
    }

    func writeChatFileExport(exportId: String, offset: UInt64, data: Data) async throws {
        try await dependencies.chatFiles.writeChatFileExport(exportId: exportId, offset: offset, data: data)
    }

    func finishChatFileExport(exportId: String) async throws {
        try await dependencies.chatFiles.finishChatFileExport(exportId: exportId)
    }

    func cancelChatFileExport(exportId: String) async throws {
        try await dependencies.chatFiles.cancelChatFileExport(exportId: exportId)
    }

    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool {
        await dependencies.confirmationPresenter.confirm(review: review, from: dependencies.productId.rawValue)
    }

    func confirmPermission(review: UserConfirmationReview) async throws -> TrUAPIPermissionDecision {
        try await dependencies.confirmationPresenter.confirmPermission(
            review: review,
            from: dependencies.productId.rawValue
        )
    }

    func chainConnect(genesisHash: Data) throws -> UInt32? {
        dependencies.chainConnections.connect(genesisHash: genesisHash)
    }

    func allowedHopEndpoints(bulletinGenesisHash: Data) async throws -> [String] {
        dependencies.chainConnections.allowedHopEndpoints(bulletinGenesisHash: bulletinGenesisHash)
    }

    func hopConnect(bulletinGenesisHash: Data, endpoint: String) throws -> UInt32? {
        try dependencies.chainConnections.hopConnect(
            bulletinGenesisHash: bulletinGenesisHash, endpoint: endpoint
        )
    }

    func chainSend(connectionId: UInt32, request: String) throws {
        try dependencies.chainConnections.send(connectionId: connectionId, request: request)
    }

    func chainClose(connectionId: UInt32) throws {
        dependencies.chainConnections.close(connectionId: connectionId)
    }

    func lookupPreimage(key: Data) async throws -> Data? {
        await dependencies.preimageCache.lookup(key: key)
    }

    func currentTheme() throws -> HostThemeSubscribeItem {
        cachedTheme.withLock { $0 }
    }

    func setExpandedCardFaceShown(shown: Bool) async throws -> ExpandedCardFaceOutcome {
        guard let cardFace else { return .notPresented }

        return await cardFace.setFaceShown(shown)
    }

    func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool {
        switch request {
        case let .chain(genesisHash):
            // Aligned with chain_connect: supported means the app holds a
            // live connection, not merely a registry entry.
            guard let chain = dependencies.chainRegistry.getChainByGenesis(
                for: genesisHash.toHex()
            ) else {
                return false
            }
            return dependencies.chainRegistry.getConnection(for: chain.chainId) != nil
        case .materials:
            return false
        }
    }

    func transactionExtensionVersions() async throws -> ExtensionVersionMap {
        try TrUAPIExtensionVersions.make(chainRegistry: dependencies.chainRegistry)
    }

    func authStateChanged(state: AuthState) {
        switch state {
        case .disconnected, .loginFailed: media.authorityLost()
        default: break
        }
        dependencies.logger.info("[truapi.auth] \(dependencies.productId): \(state.logMarker)")
    }
}

// MARK: - Theme

private extension RustProductExecutionBridge {
    @MainActor
    func observeTheme() {
        let updates = dependencies.themeManager.observeTheme()
        themeObservation = Task { @MainActor [weak self] in
            for await theme in updates {
                guard !Task.isCancelled, let self else { return }
                let item = theme.hostThemeSubscribeItem
                let changed = cachedTheme.withLock { cached in
                    guard cached != item else { return false }
                    cached = item
                    return true
                }
                if changed { execution?.notifyThemeChanged(theme: item) }
            }
        }
    }
}

// MARK: - Notify-back event handlers

extension RustProductExecutionBridge: TrUAPIChainEventHandling {
    func chainDidReceiveResponse(connectionId: UInt32, json: String) {
        execution?.notifyChainResponse(connectionId: connectionId, json: json)
    }

    func chainDidClose(connectionId: UInt32) {
        execution?.notifyChainClosed(connectionId: connectionId)
    }
}

// MARK: - Game reminders

extension RustProductExecutionBridge: GameHostBridge {
    func scheduleReminder(startsAt: UInt64) async throws {
        let asker = dependencies.reminderPermissionAsker
        let ringAlarm: Bool
        if await asker.askAlarm() {
            ringAlarm = true
        } else if await asker.askNotifications() {
            ringAlarm = false
        } else {
            throw HostRejection.Rejected(reason: "alarms and notifications are both turned off")
        }
        await dependencies.gameReminders?.schedule(
            productId: dependencies.productId,
            startsAt: Date(timeIntervalSince1970: startsAt.millisecondsToSeconds()),
            ringAlarm: ringAlarm,
            addCalendarEvent: true
        )
    }

    func cancelReminder() async throws {
        await dependencies.gameReminders?.cancel(productId: dependencies.productId)
    }
}

// MARK: - Mappers

extension Products.PermissionDecision {
    var hostDecision: TrUAPIPermissionDecision {
        switch self {
        case .allowOnce: .allowOnce
        case .allowAlways: .allowAlways
        case .deny: .deny
        }
    }
}

extension HostDevicePermissionRequest {
    /// Maps the TrUAPI device permission to the Products domain type.
    var deviceCapabilityType: DeviceCapabilityType {
        switch self {
        case .notifications: .notifications
        case .camera: .camera
        case .microphone: .microphone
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

extension RemotePermission {
    /// The Products permissions the guard asks the user about.
    func toDomainPermissions() -> [ProductPermission] {
        switch self {
        case let .remote(domains): Products.RemotePermissionRequest.remote(domains: domains).toDomainPermissions()
        case .webRtc: Products.RemotePermissionRequest.webRTC.toDomainPermissions()
        case .chainSubmit: Products.RemotePermissionRequest.chainSubmit.toDomainPermissions()
        case .preimageSubmit: Products.RemotePermissionRequest.preimageSubmit.toDomainPermissions()
        case .statementSubmit: Products.RemotePermissionRequest.statementSubmit.toDomainPermissions()
        case let .jamPeers(genesis):
            Products.RemotePermissionRequest.jamPeers(genesis: genesis.toHex(includePrefix: true)).toDomainPermissions()
        case .balanceAccess: [.balanceAccess]
        case let .nftPurseRead(owner): [.nftPurseRead(ownerProductId: owner.productId)]
        case .calling, .validator: []
        }
    }
}

extension NftPurseOwner {
    /// The owning product, or `nil` for purses of the user's own account.
    var productId: ProductId? {
        switch self {
        case let .product(productId): productId
        case .root: nil
        }
    }
}

extension HostPushNotificationRequest {
    func toScheduledNotificationRequest() -> ScheduledNotificationRequest {
        ScheduledNotificationRequest(text: text, deeplink: deeplink, scheduledAtMs: scheduledAt)
    }
}

/// Native execution closure is authoritative. Ordinary permission changes must
/// refresh settings without destroying a still-authorized product's WebView.
final class ProductExecutionRevocationObserver: @unchecked Sendable {
    private let token: NSObjectProtocol

    init(
        execution: TrUAPIProductExecutionProtocol,
        onClosed: @escaping @Sendable () async -> Void
    ) {
        token = NotificationCenter.default.addObserver(
            forName: .productPermissionAuthorizationsChanged, object: nil, queue: nil
        ) { [weak execution] _ in
            guard execution?.isClosed() == true else { return }
            Task { await onClosed() }
        }
        if execution.isClosed() {
            Task { await onClosed() }
        }
    }

    deinit {
        NotificationCenter.default.removeObserver(token)
    }
}
