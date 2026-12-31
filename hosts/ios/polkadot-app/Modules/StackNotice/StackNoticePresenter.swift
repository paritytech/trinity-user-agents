import Foundation
import TrUAPIHost

/// Shows the state of the stack the core runs, as the core's tracker decides from each status.
///
/// The core reports a status only when it changes, so the presenter shows its notice again each time the app becomes
/// active: a notice that came while no scene was connected, or whose scene the system has since disconnected, still
/// reaches the user.
@MainActor
final class StackNoticePresenter {
    private let wireframe: StackNoticeWireframeProtocol
    private let interactor: StackNoticeInteractorInputProtocol
    private let tracker: StackNoticeTracker

    private var notice: StackNotice?
    private var isRunning = false

    init(
        wireframe: StackNoticeWireframeProtocol,
        interactor: StackNoticeInteractorInputProtocol,
        tracker: StackNoticeTracker
    ) {
        self.wireframe = wireframe
        self.interactor = interactor
        self.tracker = tracker
    }

    func setup() {
        isRunning = true
        interactor.setup()
        present()
    }

    func throttle() {
        isRunning = false
        interactor.throttle()
        wireframe.hide()
    }
}

extension StackNoticePresenter: StackNoticeInteractorOutputProtocol {
    func didReceive(status: StackStatus) {
        apply(tracker.update(status: status))
    }

    func didBecomeActive() {
        present()
    }
}

private extension StackNoticePresenter {
    func apply(_ change: StackNoticeChange) {
        switch change {
        case let .show(notice):
            self.notice = notice
            present()
        case .hide:
            notice = nil
            wireframe.hide()
        case .keep:
            break
        }
    }

    func present() {
        guard isRunning, let notice else { return }

        wireframe.show(notice.message) { [weak self] in
            guard let self else { return }

            apply(tracker.close(notice: notice))
        }
    }
}

private extension StackNotice {
    var message: LocalizedStringResource {
        switch self {
        case .expired:
            .Stack.noticeExpired
        case .restartRequired:
            .Stack.noticeRestartRequired
        case let .chainsOutOfService(chains):
            .Stack.noticeChainsOutOfService(chains: chains.formatted(.list(type: .and)))
        case .misconfigured:
            .Stack.noticeMisconfigured
        case .stale:
            .Stack.noticeStale
        }
    }
}
