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
        let presenter = StackNoticePresenter(display: display, showsOperatorNotices: false)

        presenter.update(to: [.stale])
        presenter.update(to: [.stale])
        display.closeByUser()
        presenter.update(to: [])
        presenter.update(to: [.stale])
        presenter.update(to: [.restartRequired])

        #expect(display.events == [.shown(.stale), .hidden, .hidden, .hidden, .shown(.restartRequired)])
    }

    /// A user of a release build can do nothing about a stack that shut down, chains out of service or a
    /// misconfigured stack, so release builds leave them out and show a stale copy behind them. Testers see them,
    /// since they tell why the app fails.
    @Test
    func onlyTestnetBuildsShowWhatTheOperatorMustChange() {
        let release = RecordingNoticeDisplay()
        let testnet = RecordingNoticeDisplay()
        let releasePresenter = StackNoticePresenter(display: release, showsOperatorNotices: false)
        let testnetPresenter = StackNoticePresenter(display: testnet, showsOperatorNotices: true)
        let statuses: [[StackNotice]] = [
            [.expired, .stale],
            [.chainsOutOfService(chains: ["Asset Hub"])],
            [.misconfigured],
            [.restartRequired, .stale]
        ]

        for notices in statuses {
            releasePresenter.update(to: notices)
            testnetPresenter.update(to: notices)
        }

        #expect(release.events == [.shown(.stale), .hidden, .shown(.restartRequired)])
        #expect(
            testnet.events == [
                .shown(.expired),
                .shown(.chainsOutOfService(chains: ["Asset Hub"])),
                .shown(.misconfigured),
                .shown(.restartRequired)
            ]
        )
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
