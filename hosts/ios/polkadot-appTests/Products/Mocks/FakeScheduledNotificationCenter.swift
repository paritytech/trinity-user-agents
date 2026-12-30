import Foundation
import FoundationExt
import UserNotifications
@testable import polkadot_app

/// Keeps pending and delivered notifications in memory, the way the system center would report them.
final class FakeScheduledNotificationCenter: ScheduledNotificationCentering, @unchecked Sendable {
    struct AddRefused: Error, Equatable {}

    private let lock = NSLock()
    private var pending: [UNNotificationRequest] = []
    private var delivered: [UNNotification] = []
    private var attempted: [UNNotificationRequest] = []
    private var refusesAdd = false
    private var refusesNextAdd = false

    /// The booking id of the last request handed to `add`, refused or not.
    var lastAttemptedBookingId: UInt32? {
        let identifier = lock.withLock { attempted.last?.identifier }
        return identifier?.split(separator: ":").last.flatMap { UInt32($0) }
    }

    func refuseAdd() {
        lock.withLock { refusesAdd = true }
    }

    func refuseNextAdd() {
        lock.withLock { refusesNextAdd = true }
    }

    /// The pending notifications fire and their banners stay in Notification Center.
    func firePending(at date: Date) {
        lock.withLock {
            delivered += pending.map { FakeScheduledNotificationCenter.notification(request: $0, date: date) }
            pending = []
        }
    }

    /// The pending notifications fire and the user dismisses them, or the system drops them.
    func losePending() {
        lock.withLock { pending = [] }
    }

    func add(_ request: UNNotificationRequest) async throws {
        try lock.withLock {
            attempted.append(request)
            guard !refusesAdd, !refusesNextAdd else {
                refusesNextAdd = false
                throw AddRefused()
            }
            pending.append(request)
        }
    }

    func pendingNotificationRequests() async -> [UNNotificationRequest] {
        lock.withLock { pending }
    }

    func removePendingNotificationRequests(withIdentifiers identifiers: [String]) {
        lock.withLock {
            pending.removeAll { identifiers.contains($0.identifier) }
        }
    }
}

/// The `scheduledAtMs` of a notification that is an hour ahead.
func inAnHour() -> UInt64 {
    UInt64(Date(timeIntervalSinceNow: .secondsInHour).timeIntervalSince1970.milliseconds)
}

private extension FakeScheduledNotificationCenter {
    static func notification(request: UNNotificationRequest, date: Date) -> UNNotification {
        UNNotification(coder: NotificationFieldsCoder(values: ["request": request, "date": date]))!
    }
}

/// `UNNotification` has no public initialiser, so this coder feeds `init(coder:)` the fields it reads.
private final class NotificationFieldsCoder: NSCoder {
    private let values: [String: Any]

    init(values: [String: Any]) {
        self.values = values
    }

    override var allowsKeyedCoding: Bool { true }
    override var requiresSecureCoding: Bool { true }

    override func containsValue(forKey key: String) -> Bool {
        values[key] != nil
    }

    override func decodeObject(forKey key: String) -> Any? {
        values[key]
    }

    override func __decodeObject(ofClasses _: Set<AnyHashable>?, forKey key: String) -> Any? {
        values[key]
    }
}
