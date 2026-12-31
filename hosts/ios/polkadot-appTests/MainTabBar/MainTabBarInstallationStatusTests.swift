@testable import polkadot_app
import Foundation
import Testing
import TrUAPIHost

@MainActor
struct MainTabBarInstallationStatusTests {
    @Test("A phone replaced while on the dashboard hands over to the root once")
    func replacedPhoneLeavesOnce() {
        let wireframe = TabBarWireframeSpy()
        let presenter = MainTabBarPresenter(
            interactor: IdleTabBarInteractor(),
            wireframe: wireframe,
            chipViewModelFactory: SPATabChipViewModelFactory(flowStateProvider: SPAFlowStateProvider()),
            fundingActivity: FundingActivityCenter(service: FundingService(logger: MockLogger()), logger: MockLogger()),
            stackName: nil
        )
        let newPhone = polkadot_app.ActiveInstallation(
            installationId: Data(repeating: 0x02, count: 32),
            deviceModel: "iPhone 17 Pro",
            operatingSystem: "iOS 26.1",
            activatedAt: 1
        )

        presenter.didReceiveInstallationStatus(.unknown)
        presenter.didReceiveInstallationStatus(.active)
        #expect(wireframe.leaveCount == 0)

        presenter.didReceiveInstallationStatus(.inactive(newPhone))
        presenter.didReceiveInstallationStatus(.unreadable)

        #expect(wireframe.leaveCount == 1)
    }
}

private final class IdleTabBarInteractor: MainTabBarInteractorInputProtocol {
    func setup() {}
    func openProviderFrame(_: FundingFrameRequest) {}
}

@MainActor
private final class TabBarWireframeSpy: MainTabBarWireframeProtocol {
    private(set) var leaveCount = 0

    func leaveReplacedInstallation() {
        leaveCount += 1
    }

    func showPolkadotSignIn(with _: URL, view _: MainTabBarViewProtocol?) {}
    func showPaymentsSetupNotice(isVisible _: Bool) {}
    func openProduct(productId _: ProductId) {}
    func openChat(_: ChatOpenModel) {}
    func showConnectionStatus(_: ConnectionStatusSheetViewModel, from _: MainTabBarViewProtocol?) {}
    func showSettings(from _: MainTabBarViewProtocol?) {}
    func showDeviceTransferRequest(_: DeviceTransferRequest, from _: MainTabBarViewProtocol?) {}
    func attachFunding(view _: MainTabBarViewProtocol?) {}
    func presentFunding(_: FundingEntry) {}
    func presentProviderFrame(_: FundingFrame) {}
    func closeProviderFrames(entryId _: String) {}
    func showProviderFrameNotice(for _: FundingFrameRequest, onShow _: @escaping () -> Void) {}
    func showProviderNotWorking(_: ProductId) {}
    func showBackupSettings(from _: MainTabBarViewProtocol?) {}
}
