import Foundation
import Testing
import TrUAPIHost
@testable import polkadot_app

private let provider = try! ProductId("provider.dot")

/// The main tab bar shows what the core asks of the app's screens: a
/// provider's screen opens at once while its session is on screen, and after
/// a tap on a notice otherwise.
@MainActor
struct FundingTabBarTests {
    @Test
    func anAskForTheSessionOnScreenOpensAtOnce() {
        let (presenter, wireframe, interactor) = makePresenter(showing: ["intent"])

        presenter.didReceive(fundingEvent: .providerScreenRequested(request("intent")))

        #expect(interactor.opened == [request("intent")])
        #expect(wireframe.notices.isEmpty)
    }

    @Test
    func anAskForASessionOffScreenOpensFromTheNotice() throws {
        let (presenter, wireframe, interactor) = makePresenter(showing: [])

        presenter.didReceive(fundingEvent: .providerScreenRequested(request("intent")))
        #expect(interactor.opened.isEmpty)

        let show = try #require(wireframe.notices.first)
        show()
        #expect(interactor.opened == [request("intent")])
    }

    @Test
    func anOpenedScreenIsShown() {
        let (presenter, wireframe, _) = makePresenter(showing: [])

        presenter.didReceive(fundingEvent: .presentProviderScreen(screen("intent")))

        #expect(wireframe.presentedScreens == ["intent"])
        #expect(wireframe.notices.isEmpty)
    }

    private func makePresenter(
        showing: Set<String>
    ) -> (MainTabBarPresenter, FundingWireframeSpy, FundingInteractorSpy) {
        let wireframe = FundingWireframeSpy()
        let interactor = FundingInteractorSpy()
        let activity = FundingActivityCenter(service: FundingService(logger: MockLogger()), logger: MockLogger())
        showing.forEach { activity.flowOpened(entryId: $0) }
        let presenter = MainTabBarPresenter(
            interactor: interactor,
            wireframe: wireframe,
            chipViewModelFactory: SPATabChipViewModelFactory(flowStateProvider: SPAFlowStateProvider()),
            fundingActivity: activity
        )
        return (presenter, wireframe, interactor)
    }

    private func request(_ entryId: String) -> FundingProviderScreenRequest {
        FundingProviderScreenRequest(entryId: entryId, providerId: provider)
    }

    private func screen(_ entryId: String) -> FundingProviderScreen {
        FundingProviderScreen(
            id: UUID(),
            entryId: entryId,
            providerId: provider,
            target: .app(route: "/"),
            awaitsUserTransfer: false
        )
    }
}

private final class FundingInteractorSpy: MainTabBarInteractorInputProtocol {
    private(set) var opened: [FundingProviderScreenRequest] = []

    func setup() {}

    func allowProviderScreen(_ request: FundingProviderScreenRequest) {
        opened.append(request)
    }
}

@MainActor
private final class FundingWireframeSpy: MainTabBarWireframeProtocol {
    private(set) var presentedScreens: [String] = []
    /// What each notice's Show does.
    private(set) var notices: [() -> Void] = []

    func presentProviderScreen(_ screen: FundingProviderScreen) {
        presentedScreens.append(screen.entryId)
    }

    func showProviderScreenNotice(for _: FundingProviderScreenRequest, onShow: @escaping () -> Void) {
        notices.append(onShow)
    }

    func showPolkadotSignIn(with _: URL, view _: MainTabBarViewProtocol?) {}
    func showPaymentsSetupNotice(isVisible _: Bool) {}
    func openProduct(productId _: ProductId) {}
    func openChat(_: ChatOpenModel) {}
    func showConnectionStatus(_: ConnectionStatusSheetViewModel, from _: MainTabBarViewProtocol?) {}
    func showSettings(from _: MainTabBarViewProtocol?) {}
    func attachFunding(view _: MainTabBarViewProtocol?) {}
    func presentFunding(_: FundingEntry) {}
    func closeProviderScreens(entryId _: String) {}
    func showProviderNotWorking(_: ProductId) {}
    func showBackupSettings(from _: MainTabBarViewProtocol?) {}
    func showDeviceTransferRequest(_: DeviceTransferRequest, from _: MainTabBarViewProtocol?) {}
    func leaveReplacedInstallation() {}
}
