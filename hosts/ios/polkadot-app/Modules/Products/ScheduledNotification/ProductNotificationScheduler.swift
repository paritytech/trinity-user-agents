import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import IssueMonitoring
import Operation_iOS
import Products
import StructuredConcurrency
import UserNotifications

protocol ProductNotificationScheduling {
    /// Shows `title` when given and the product id otherwise. Only the core
    /// decides a product may name its title, so callers pass one from the core.
    func schedule(
        productId: ProductId,
        title: String?,
        request: ScheduledNotificationRequest
    ) async throws -> UInt32

    func cancel(productId: ProductId, notificationId: UInt32) async throws

    func cancelAll(forProductId productId: ProductId) async throws
}

/// The part of the system notification center the scheduler uses.
protocol ScheduledNotificationCentering: Sendable {
    func add(_ request: UNNotificationRequest) async throws

    func pendingNotificationRequests() async -> [UNNotificationRequest]

    func removePendingNotificationRequests(withIdentifiers identifiers: [String])
}

extension UNUserNotificationCenter: ScheduledNotificationCentering {}

actor ProductNotificationScheduler: ProductNotificationScheduling {
    static let shared = ProductNotificationScheduler()

    private static let globalSlotLimit = 64

    private let storageFacade: StorageFacadeProtocol
    private let notificationCenter: any ScheduledNotificationCentering
    private let mapper: AnyCoreDataMapper<ScheduledNotificationEntry, CDScheduledNotification>
    private let diagnostics: ProductNotificationDiagnostics
    private let applicationStateStreams: ApplicationStateStreamFactory
    private let logger: LoggerProtocol

    // Actor methods interleave at each await, so a sweep could read the slot count a booking is about to change.
    private let operations = SerialOperationQueue()
    /// Cancelled entries that the store may still have. A sweep prunes them, since setting them again would undo the
    /// cancel.
    private var undeletedIdentifiers: Set<String> = []
    private var becameActive: Task<Void, Never>?

    init(
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        notificationCenter: any ScheduledNotificationCentering = UNUserNotificationCenter.current(),
        diagnostics: ProductNotificationDiagnostics = ProductNotificationDiagnostics(
            recorder: IssueMonitoringFactory.createHostEventRecorder(),
            breadcrumbs: IssueMonitoringFactory.createHostBreadcrumbRecorder()
        ),
        applicationStateStreams: ApplicationStateStreamFactory = ApplicationStateStreamFactory(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.storageFacade = storageFacade
        self.notificationCenter = notificationCenter
        mapper = AnyCoreDataMapper(ScheduledNotificationMapper())
        self.diagnostics = diagnostics
        self.applicationStateStreams = applicationStateStreams
        self.logger = logger
    }

    /// Sweeps now and at every activation, since a launch passes its first activation before the services start.
    func start() {
        guard becameActive == nil else {
            return
        }
        let events = applicationStateStreams.stream(for: .didBecomeActive)
        becameActive = Task { [weak self] in
            await self?.sweepInTurn()
            for await _ in events {
                guard let self else {
                    return
                }
                await sweepInTurn()
            }
        }
    }

    func schedule(
        productId: ProductId,
        title: String?,
        request: ScheduledNotificationRequest
    ) async throws -> UInt32 {
        let notificationId = try await operations.run { [self] in
            try await book(productId: productId, title: title, request: request)
        }
        guard Task.isCancelled else {
            return notificationId
        }

        // The queue runs the booking on its own task, so cancelling the caller cannot stop it.
        try await cancel(productId: productId, notificationId: notificationId)
        throw CancellationError()
    }

    func cancel(productId: ProductId, notificationId: UInt32) async throws {
        try await operations.run { [self] in
            try await cancelBooking(productId: productId, notificationId: notificationId)
        }
    }

    func cancelAll(forProductId productId: ProductId) async throws {
        try await operations.run { [self] in
            try await cancelBookings(productId: productId)
        }
    }

    static func makeContent(
        productId: ProductId,
        title: String?,
        request: ScheduledNotificationRequest
    ) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = title ?? productId.rawValue
        content.body = request.text
        content.sound = .default

        var userInfo: [String: Any] = [
            PushNotificationKeys.pushSource: PushNotificationSource.products.rawValue
        ]

        if let deeplink = request.deeplink {
            userInfo[PushNotificationKeys.deeplink] = deeplink
        }

        content.userInfo = userInfo
        return content
    }
}

// MARK: - Private

private extension ProductNotificationScheduler {
    func book(
        productId: ProductId,
        title: String?,
        request: ScheduledNotificationRequest
    ) async throws -> UInt32 {
        let repository = createRepository()
        try await reporting(.sweepFailed, productId: productId) { try await sweep() }
        // iOS has one limit for the whole app, so this counts what iOS holds. Game reminders are not counted.
        let currentCount = await notificationCenter.pendingNotificationRequests()
            .count { $0.identifier.hasPrefix(ScheduledNotificationEntry.unIdentifierPrefix) }
        let notificationId = try await reporting(.readFailed, productId: productId) {
            try await generateUniqueId(productId: productId)
        }

        guard currentCount < Self.globalSlotLimit else {
            diagnostics.refused(productId: productId, booked: UInt64(currentCount))
            throw ProductNativeApiError.scheduleLimitReached
        }

        let entry = ScheduledNotificationEntry(
            productId: productId,
            notificationId: notificationId,
            title: title,
            request: request
        )

        try await reporting(.addFailed, productId: productId, notificationId: notificationId) {
            try await notificationCenter.add(makeRequest(entry: entry, request: request))
        }
        try await reporting(.storeFailed, productId: productId, notificationId: notificationId) {
            try await store(entry, in: repository)
        }

        logger.debug("Scheduled push notification for \(productId)")

        return notificationId
    }

    func reporting<T>(
        _ reason: ProductNotificationDiagnostics.Reason,
        productId: ProductId,
        notificationId: UInt32? = nil,
        _ step: () async throws -> T
    ) async throws -> T {
        do {
            return try await step()
        } catch {
            diagnostics.notScheduled(productId: productId, notificationId: notificationId, reason: reason, error: error)
            throw error
        }
    }

    func store(
        _ entry: ScheduledNotificationEntry,
        in repository: AnyDataProviderRepository<ScheduledNotificationEntry>
    ) async throws {
        do {
            try await repository.saveOperation({ [entry] }, { [] }).asyncExecute()
        } catch {
            notificationCenter.removePendingNotificationRequests(withIdentifiers: [entry.unIdentifier])
            throw error
        }
    }

    func makeRequest(
        entry: ScheduledNotificationEntry,
        request: ScheduledNotificationRequest
    ) -> UNNotificationRequest {
        UNNotificationRequest(
            identifier: entry.unIdentifier,
            content: Self.makeContent(productId: entry.productId, title: entry.title, request: request),
            trigger: makeTrigger(scheduledAtMs: request.scheduledAtMs)
        )
    }

    func cancelBooking(productId: ProductId, notificationId: UInt32) async throws {
        await sweepLoggingFailure()

        let entry = ScheduledNotificationEntry(
            productId: productId,
            notificationId: notificationId
        )

        notificationCenter.removePendingNotificationRequests(
            withIdentifiers: [entry.unIdentifier]
        )

        try await deleting([entry.identifier]) {
            let repository = createRepository()
            let storedEntry = try await repository.fetchOperation(by: { entry.identifier }, options: .init())
                .asyncExecute()
            guard storedEntry != nil else { return }

            try await repository.saveOperation({ [] }, { [entry.identifier] }).asyncExecute()

            logger.debug("Cancelled notification \(notificationId) \(productId)")
        }
    }

    func cancelBookings(productId: ProductId) async throws {
        await sweepLoggingFailure()

        let repository = createProductRepository(productId: productId)

        let entries = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        guard !entries.isEmpty else { return }

        let unIdentifiers = entries.map(\.unIdentifier)
        notificationCenter.removePendingNotificationRequests(withIdentifiers: unIdentifiers)

        try await deleting(entries.map(\.identifier)) {
            try await repository.deleteAllOperation().asyncExecute()
        }

        logger.debug("Cancelled notifications \(productId)")
    }

    func deleting(_ identifiers: [String], _ step: () async throws -> Void) async throws {
        undeletedIdentifiers.formUnion(identifiers)
        try await step()
        undeletedIdentifiers.subtract(identifiers)
    }

    func createRepository() -> AnyDataProviderRepository<ScheduledNotificationEntry> {
        AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: nil,
                sortDescriptors: [],
                mapper: mapper
            )
        )
    }

    func createProductRepository(
        productId: ProductId
    ) -> AnyDataProviderRepository<ScheduledNotificationEntry> {
        let filter = NSPredicate(
            format: "%K == %@",
            #keyPath(CDScheduledNotification.productId),
            productId.rawValue
        )

        return AnyDataProviderRepository(
            storageFacade.createRepository(
                filter: filter,
                sortDescriptors: [],
                mapper: mapper
            )
        )
    }

    func sweepInTurn() async {
        await operations.run { [self] in
            await sweepLoggingFailure()
        }
    }

    func sweepLoggingFailure() async {
        do {
            try await sweep()
        } catch {
            logger.warning("Scheduled notification sweep failed: \(error)")
        }
    }

    /// Goes through the entries iOS does not hold. One whose time is ahead is set again, since `StackReminderCanceller`
    /// may have removed it from iOS. The others are pruned, and so are those in `undeletedIdentifiers`.
    func sweep() async throws {
        let repository = createRepository()
        let dbEntries = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        guard !dbEntries.isEmpty else { return }

        let pendingRequests = await notificationCenter.pendingNotificationRequests()
        let pendingIdentifiers = Set(pendingRequests.map(\.identifier))

        var staleEntries: [ScheduledNotificationEntry] = []
        for entry in dbEntries where !pendingIdentifiers.contains(entry.unIdentifier) {
            if !undeletedIdentifiers.contains(entry.identifier),
               let request = entry.request, delay(until: request.scheduledAtMs) != nil {
                await setAgain(entry, request: request)
            } else {
                staleEntries.append(entry)
            }
        }

        guard !staleEntries.isEmpty else { return }

        let staleIdentifiers = staleEntries.map(\.identifier)
        try await repository.saveOperation({ [] }, { staleIdentifiers }).asyncExecute()
        undeletedIdentifiers.subtract(staleIdentifiers)

        logger.debug("Pruned \(staleEntries.count) stale scheduled notification entries")
    }

    /// A failure is only logged, so it stops neither a booking nor the other entries. The next sweep tries again.
    func setAgain(_ entry: ScheduledNotificationEntry, request: ScheduledNotificationRequest) async {
        do {
            try await notificationCenter.add(makeRequest(entry: entry, request: request))
        } catch {
            logger.warning("Failed to set notification \(entry.identifier) again: \(error)")
        }
    }

    func generateUniqueId(productId: ProductId) async throws -> UInt32 {
        let repository = createProductRepository(productId: productId)
        let existingIds = try await Set(
            repository.fetchAllOperation(with: .init())
                .asyncExecute()
                .map(\.notificationId)
        )

        var candidate = Self.hashId(productId: productId)

        while existingIds.contains(candidate) {
            candidate &+= 1
        }

        return candidate
    }

    static func hashId(productId: ProductId) -> UInt32 {
        var hasher = Hasher()
        hasher.combine(productId)
        hasher.combine(Date().timeIntervalSince1970)
        return UInt32(truncatingIfNeeded: hasher.finalize())
    }

    func makeTrigger(scheduledAtMs: UInt64?) -> UNNotificationTrigger {
        UNTimeIntervalNotificationTrigger(timeInterval: delay(until: scheduledAtMs) ?? 1, repeats: false)
    }

    /// Nil without a time, or when it has passed.
    func delay(until scheduledAtMs: UInt64?) -> TimeInterval? {
        guard let scheduledAtMs else {
            return nil
        }
        let delay = Date(milliseconds: scheduledAtMs).timeIntervalSinceNow
        return delay > 0 ? delay : nil
    }
}
