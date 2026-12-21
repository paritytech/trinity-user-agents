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
        let preimageCache: TrUAPIPreimageLookuping
        let hostProvider: ProductHostProviding
        let themeManager: ThemeManagerProtocol
        let logger: CoreEventLoggerProtocol
    }

    let storage: HostStorageBackend
    let coreStorage: HostCoreStorageBackend

    private let dependencies: Dependencies
    private weak var execution: TrUAPIProductExecutionProtocol?
    /// Weak because the card owns the runtime that retains this bridge.
    private weak var card: (any ExpandedCardCovering)?
    private let cachedTheme = OSAllocatedUnfairLock(
        uncheckedState: HostThemeSubscribeItem(name: .default, variant: .dark)
    )
    private var themeObservation: Task<Void, Never>?

    init(dependencies: Dependencies, card: (any ExpandedCardCovering)? = nil) {
        self.dependencies = dependencies
        self.card = card
        storage = ProductStorageBackend(storage: dependencies.productStorage)
        coreStorage = CoreStorageBackend(storage: dependencies.coreStorage)
    }

    /// Attach the opened execution so callbacks can notify it in place.
    func attach(_ execution: TrUAPIProductExecutionProtocol) {
        self.execution = execution
        dependencies.chainConnections.eventHandler = self
        observeTheme()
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
        if url == notificationSettingsUrl() {
            do {
                try await dependencies.navigationRouter.openNotificationSettings()
            } catch {
                dependencies.logger.error("[truapi] notification settings did not open: \(error)")
                throw HostNavigateToError.Unknown(reason: "notification settings did not open: \(error)")
            }
            return
        }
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
        try await dependencies.permissionGuard.requestPermissionsDecision(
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

    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool {
        await dependencies.confirmationPresenter.confirm(review: review)
    }

    func confirmPermission(review: UserConfirmationReview) async throws -> TrUAPIPermissionDecision {
        await dependencies.confirmationPresenter.confirmPermission(review: review)
    }

    func chainConnect(genesisHash: Data) throws -> UInt32? {
        dependencies.chainConnections.connect(genesisHash: genesisHash)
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

    func setExpandedCardCovered(covered: Bool) async throws -> ExpandedCardCoverOutcome {
        guard let card else { return .notPresented }

        return await card.setCardCovered(covered)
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
}

// MARK: - Theme

private extension RustProductExecutionBridge {
    func observeTheme() {
        themeObservation?.cancel()
        let themeManager = dependencies.themeManager
        themeObservation = Task { @MainActor [weak self] in
            for await theme in themeManager.observeTheme() {
                guard let self else { return }
                let item = theme.hostThemeSubscribeItem
                cachedTheme.withLock { $0 = item }
                execution?.notifyThemeChanged(theme: item)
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
    func scheduleReminder(startsAt: UInt64) async throws -> HostRemindNextGameResponse {
        let startDate = Date(timeIntervalSince1970: startsAt.millisecondsToSeconds())
        let reply: HostRemindNextGameResponse
        do {
            reply = try await askReminderPermissions(dependencies.reminderPermissionAsker)
        } catch {
            await dependencies.gameReminders?.cancel(productId: dependencies.productId)
            throw HostRejection.Rejected(reason: error.reason)
        }
        await dependencies.gameReminders?.schedule(
            productId: dependencies.productId,
            startsAt: startDate,
            ringAlarm: reply.alarm == .granted,
            addCalendarEvent: true
        )
        return reply
    }

    func cancelReminder() async throws {
        await dependencies.gameReminders?.cancel(productId: dependencies.productId)
    }
}

private extension RustProductExecutionBridge {
    /// The alarm delivers the reminder where AlarmKit exists, and notifications below iOS 26.1. The
    /// calendar is asked once delivery is allowed.
    func askReminderPermissions(
        _ asker: ReminderPermissionAsking
    ) async throws(ReminderRefusal) -> HostRemindNextGameResponse {
        let alarmIsAvailable = asker.alarmIsAvailable()
        if alarmIsAvailable {
            guard await asker.askAlarm() else {
                throw .alarms
            }
        } else {
            guard await asker.askNotifications() else {
                throw .notifications
            }
        }
        guard await asker.askCalendar() else {
            throw .calendar
        }
        return HostRemindNextGameResponse(
            alarm: alarmIsAvailable ? .granted : .notAsked,
            notifications: alarmIsAvailable ? .notAsked : .granted,
            calendar: .granted
        )
    }
}

/// A reminder permission the player refused.
private enum ReminderRefusal: Error {
    case alarms
    case notifications
    case calendar

    /// The fixed reason the product receives.
    var reason: String {
        switch self {
        case .alarms: "alarms are turned off"
        case .notifications: "notifications are not allowed"
        case .calendar: "calendar access is turned off"
        }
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
        case .balanceAccess: [.balanceAccess]
        case let .nftPurseRead(owner): [.nftPurseRead(ownerProductId: owner.productId)]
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
