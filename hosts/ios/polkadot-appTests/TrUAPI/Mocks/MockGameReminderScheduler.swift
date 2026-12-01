import struct TrUAPIHost.ProductId
import Foundation
import Products
@testable import polkadot_app

@MainActor
final class MockGameReminderScheduler: ProductGameReminderScheduling {
    struct Call: Equatable {
        let productId: ProductId
        let startsAt: Date
        let ringAlarm: Bool
        let addCalendarEvent: Bool
    }

    struct Refusal: Equatable {
        let productId: ProductId
        let startsAt: Date
        let reason: GameReminderEvent.SkipReason
    }

    private(set) var scheduled: [Call] = []
    private(set) var cancelled: [ProductId] = []
    private(set) var refused: [Refusal] = []

    func schedule(
        productId: ProductId,
        startsAt: Date,
        ringAlarm: Bool,
        addCalendarEvent: Bool
    ) async {
        scheduled.append(
            Call(productId: productId, startsAt: startsAt, ringAlarm: ringAlarm, addCalendarEvent: addCalendarEvent)
        )
    }

    func cancel(productId: ProductId) {
        cancelled.append(productId)
    }

    func refuse(productId: ProductId, startsAt: Date, reason: GameReminderEvent.SkipReason) {
        refused.append(Refusal(productId: productId, startsAt: startsAt, reason: reason))
    }
}
