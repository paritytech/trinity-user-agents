import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct StackNoticePresenterTests {
    private let wireframe = RecordingNoticeWireframe()
    private let presenter: StackNoticePresenter

    init() {
        presenter = StackNoticePresenter(
            wireframe: wireframe,
            interactor: makeStackNoticeInteractor(),
            tracker: StackNoticeTracker(audience: .testers)
        )
    }

    /// The core's tracker decides what the banner does, and the close button has to reach it, or a notice the user
    /// closed would come back with the next status.
    @Test
    func theBannerFollowsTheTrackerAndClosingReachesIt() {
        presenter.setup()
        presenter.didReceive(status: makeStackStatus(stale: true))
        presenter.didReceive(status: makeStackStatus(stale: true))
        wireframe.simulateClose()
        presenter.didReceive(status: makeStackStatus())
        presenter.didReceive(status: makeStackStatus(stale: true))
        presenter.didReceive(status: makeStackStatus(restartRequired: true))

        #expect(wireframe.events == [.shown(.Stack.noticeStale), .hidden, .shown(.Stack.noticeRestartRequired)])
    }

    /// Every coordinator of the run shares the presenter. One that stops hides the banner, nothing shows until the
    /// next one starts, and that one shows the notice of the latest status.
    @Test
    func theBannerShowsOnlyWhileTheDashboardServicesRun() {
        presenter.didReceive(status: makeStackStatus(stale: true))
        presenter.setup()
        presenter.throttle()
        presenter.didReceive(status: makeStackStatus(restartRequired: true))
        presenter.didBecomeActive()
        #expect(wireframe.events == [.shown(.Stack.noticeStale), .hidden])

        presenter.setup()
        #expect(wireframe.events == [.shown(.Stack.noticeStale), .hidden, .shown(.Stack.noticeRestartRequired)])
    }

    /// The core reports a status only when it changes, so the notice comes back each time the app becomes active,
    /// but one the user closed stays closed.
    @Test
    func anActivationShowsTheNoticeAgainUnlessTheUserClosedIt() {
        presenter.setup()
        presenter.didReceive(status: makeStackStatus(stale: true))
        presenter.didBecomeActive()
        wireframe.simulateClose()
        presenter.didBecomeActive()

        #expect(wireframe.events == [.shown(.Stack.noticeStale), .shown(.Stack.noticeStale), .hidden])
    }
}
