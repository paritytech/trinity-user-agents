@testable import polkadot_app
import Foundation

@MainActor
final class RecordingRootStateObserver: RootStateObserving {
    enum Event: Equatable, Sendable {
        case createdWallets
        case restoredWallets
        case decidedBroken
        case claimedUsername
        case decidedClaim
        case selectedTheme
        case settledInstallationStatus
        case confirmedDeviceTransfer
    }

    private let recorder = DeviceSyncTestEventRecorder<Event>()

    var events: [Event] { recorder.snapshot }

    func waitForEvents(_ count: Int) async -> [Event] {
        await recorder.waitForCount(count)
    }

    func didCreateWallets() { recorder.record(.createdWallets) }
    func didRestoreWallets() { recorder.record(.restoredWallets) }
    func didDecideBroken() { recorder.record(.decidedBroken) }
    func didClaimUsername() { recorder.record(.claimedUsername) }
    func didDecideClaim() { recorder.record(.decidedClaim) }
    func didSelectTheme() { recorder.record(.selectedTheme) }
    func didSettleInstallationStatus() { recorder.record(.settledInstallationStatus) }
    func didConfirmDeviceTransfer(_: DeviceTransferRequest) { recorder.record(.confirmedDeviceTransfer) }
}
