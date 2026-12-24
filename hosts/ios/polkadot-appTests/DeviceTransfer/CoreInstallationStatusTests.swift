@testable import polkadot_app
import AsyncExtensions
import Foundation
import Testing
import TrUAPIHost

@Suite(.timeLimit(.minutes(1)))
struct CoreInstallationStatusTests {
    private let reported = DeviceSyncTestEventRecorder<TrUAPIInstallationStatus>()

    @Test("Each saved status has its counterpart in the core, and a record that can't be read still means inactive")
    func savedStatusMapsToCoreStatus() {
        let otherPhone = makeInstallation()

        #expect(TrUAPIInstallationStatus(nil) == .unknown)
        #expect(TrUAPIInstallationStatus(.active) == .active)
        #expect(TrUAPIInstallationStatus(.unreadable) == .inactive(active: nil))
        #expect(TrUAPIInstallationStatus(.inactive(otherPhone)) == .inactive(active: TrUAPIActiveInstallation(
            installationId: otherPhone.installationId,
            deviceModel: otherPhone.deviceModel,
            operatingSystem: otherPhone.operatingSystem,
            activatedAt: otherPhone.activatedAt
        )))
    }

    @Test("The service reports unknown on every launch, which must not replace the saved status in the core")
    func unknownIsNotForwarded() async {
        let forwarder = CoreInstallationStatusForwarder(
            installationObserver: FixedInstallationObserver(statuses: [.unknown, .active, .unreadable]),
            reportToCore: { [reported] in reported.record($0) },
            logger: MockLogger()
        )

        forwarder.setup()
        let statuses = await reported.waitForCount(2)

        #expect(statuses == [.active, .inactive(active: nil)])
        withExtendedLifetime(forwarder) {}
    }

    private func makeInstallation() -> polkadot_app.ActiveInstallation {
        polkadot_app.ActiveInstallation(
            installationId: Data(repeating: 0x02, count: 32),
            deviceModel: "iPhone 17 Pro",
            operatingSystem: "iOS 26.1",
            activatedAt: 1
        )
    }
}

private struct FixedInstallationObserver: CurrentInstallationObserving {
    let statuses: [polkadot_app.InstallationStatus]

    var statusStream: AnyAsyncSequence<polkadot_app.InstallationStatus> {
        AsyncStream { continuation in
            statuses.forEach { continuation.yield($0) }
            continuation.finish()
        }.eraseToAnyAsyncSequence()
    }
}
