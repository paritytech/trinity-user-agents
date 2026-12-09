import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct StackNoticePresenterTests {
    /// The core reports a status whenever any part of it changes, such as the outcome of the last fetch, and a
    /// chain behind a load balancer can come and go, so the same notice comes back many times. Showing it again
    /// after the user closed it would be noise, while a notice they have not seen still shows.
    @Test
    func aClosedNoticeStaysClosedAndANewOneShows() {
        let display = RecordingNoticeDisplay()
        let presenter = StackNoticePresenter(display: display)

        presenter.update(to: .stale)
        presenter.update(to: .stale)
        display.closeByUser()
        presenter.update(to: nil)
        presenter.update(to: .stale)
        presenter.update(to: .restartRequired)

        #expect(display.events == [.shown(.stale), .hidden, .hidden, .hidden, .shown(.restartRequired)])
    }
}

@MainActor
private final class RecordingNoticeDisplay: StackNoticeDisplaying {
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
