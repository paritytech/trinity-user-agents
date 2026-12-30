import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import Keystore_iOS
import PolkadotUI
import Products
import UIKit
import UIKitExt
@testable import polkadot_app

final class GameReminderCenterFakes: @unchecked Sendable {
    var now: Date
    var applicationState: UIApplication.State = .active
    var opened: [ProductId] = []
    var openNavigates = true
    let calendar = RecordingCalendar()
    let recorder = RecordingHostEventRecorder()
    private let alarmAvailable: Bool
    private var alarms: [ProductId: RecordingGameReminder] = [:]
    private var notifications: [ProductId: RecordingGameReminder] = [:]

    init(now: Date, alarmAvailable: Bool) {
        self.now = now
        self.alarmAvailable = alarmAvailable
    }

    func alarm(for productId: ProductId) -> RecordingGameReminder {
        reminder(in: &alarms, for: productId)
    }

    func notification(for productId: ProductId) -> RecordingGameReminder {
        reminder(in: &notifications, for: productId)
    }

    private func reminder(
        in store: inout [ProductId: RecordingGameReminder],
        for productId: ProductId
    ) -> RecordingGameReminder {
        if let reminder = store[productId] {
            return reminder
        }
        let reminder = RecordingGameReminder()
        store[productId] = reminder
        return reminder
    }
}

extension GameReminderCenterFakes: ProductGameReminderServicesMaking, ApplicationStateProviding, ProductOpening,
    CurrentDateProviding {
    func makeAlarm(for productId: ProductId) -> (any GameStartReminderServicing)? {
        alarmAvailable ? alarm(for: productId) : nil
    }

    func makeNotification(for productId: ProductId) -> any GameStartReminderServicing {
        notification(for: productId)
    }

    func makeCalendar() -> any GameCalendarServicing {
        calendar
    }

    func open(productId: ProductId) -> Bool {
        opened.append(productId)
        return openNavigates
    }
}

@MainActor
extension GameReminderCenterFakes {
    static func makeCenter(
        now: Date,
        alarmAvailable: Bool = true,
        settings: SettingsManagerProtocol = InMemorySettingsManager()
    ) -> (center: ProductGameReminderCenter, fakes: GameReminderCenterFakes) {
        let fakes = GameReminderCenterFakes(now: now, alarmAvailable: alarmAvailable)
        let center = ProductGameReminderCenter(
            dependencies: .init(
                services: fakes,
                settingsManager: settings,
                applicationState: fakes,
                applicationStateStreams: ApplicationStateStreamFactory(),
                productOpener: fakes,
                dateProvider: fakes
            )
        )
        center.start()
        return (center, fakes)
    }
}

extension ProductGameReminderCenter {
    func schedule(productId: ProductId, startsAt: Date, addCalendarEvent: Bool) async {
        await schedule(productId: productId, startsAt: startsAt, ringAlarm: true, addCalendarEvent: addCalendarEvent)
    }
}
