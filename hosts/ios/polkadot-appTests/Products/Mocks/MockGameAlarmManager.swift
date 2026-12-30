import Foundation
@testable import polkadot_app

@available(iOS 26.1, *)
final class MockGameAlarmManager: GameAlarmManaging, @unchecked Sendable {
    var isAuthorized = true
    var scheduleError: Error?
    var refusedCancel: UUID?
    /// One element for each scheduled alarm.
    let schedules = AsyncStream<Void>.makeStream()
    private(set) var scheduled: [(id: UUID, date: Date)] = []
    private(set) var cancelled: [UUID] = []

    func alarmIds() throws -> [UUID] {
        scheduled.map(\.id).filter { !cancelled.contains($0) }
    }

    func scheduleGameAlarm(id: UUID, at date: Date, playIntent _: GameAlarmPlayIntent) async throws {
        if let scheduleError {
            throw scheduleError
        }
        scheduled.append((id, date))
        schedules.continuation.yield()
    }

    func cancel(id: UUID) throws {
        if id == refusedCancel {
            throw CocoaError(.featureUnsupported)
        }
        cancelled.append(id)
    }
}
