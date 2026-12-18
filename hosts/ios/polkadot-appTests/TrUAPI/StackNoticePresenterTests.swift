import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct StackNoticePresenterTests {
    /// The core's tracker decides what the banner does, and the close button has to reach it, or a notice the user
    /// closed would come back with the next status.
    @Test
    func theBannerFollowsTheTrackerAndClosingReachesIt() {
        let display = RecordingNoticeDisplay()
        let presenter = StackNoticePresenter(display: display, tracker: StackNoticeTracker(audience: .testers))

        presenter.update(to: makeStackStatus(stale: true))
        presenter.update(to: makeStackStatus(stale: true))
        display.closeByUser()
        presenter.update(to: makeStackStatus())
        presenter.update(to: makeStackStatus(stale: true))
        presenter.update(to: makeStackStatus(restartRequired: true))

        #expect(display.events == [.shown(.stale), .hidden, .shown(.restartRequired)])
    }
}

@MainActor
private final class RecordingNoticeDisplay: StackNoticeBannerProtocol {
    enum Event: Equatable {
        case shown(StackNotice)
        case hidden
    }

    private(set) var events: [Event] = []
    private var onClose: (() -> Void)?

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        events.append(.shown(notice))
        self.onClose = onClose
    }

    func hide() {
        events.append(.hidden)
    }

    func closeByUser() {
        onClose?()
    }
}
