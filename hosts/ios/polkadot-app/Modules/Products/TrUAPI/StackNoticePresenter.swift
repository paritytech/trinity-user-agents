import FoundationExt
import TrUAPIHost
import UIKit

/// Takes each status of the stack the core runs.
@MainActor
protocol StackNoticePresenterProtocol: AnyObject, Sendable {
    func update(to status: StackStatus)
}

/// Where a stack notice appears.
@MainActor
protocol StackNoticeBannerProtocol: AnyObject {
    /// Shows `notice` until ``hide()``.
    func show(_ notice: StackNotice, onClose: @escaping () -> Void)
    func hide()
}

/// Shows the state of the stack the core runs, as the core's tracker decides from each status, while the
/// dashboard's services run.
///
/// The core reports a status only when it changes, so the presenter shows its notice again each time the app becomes
/// active: a notice that came while no scene was connected, or whose scene the system has since disconnected, still
/// reaches the user.
@MainActor
final class StackNoticePresenter: StackNoticePresenterProtocol {
    private let display: StackNoticeBannerProtocol
    private let tracker: StackNoticeTracker
    private let appStateStreamFactory: ApplicationStateStreamFactory

    private var notice: StackNotice?
    private var activationTask: Task<Void, Never>?

    init(
        display: StackNoticeBannerProtocol,
        tracker: StackNoticeTracker,
        appStateStreamFactory: ApplicationStateStreamFactory
    ) {
        self.display = display
        self.tracker = tracker
        self.appStateStreamFactory = appStateStreamFactory
    }

    deinit {
        activationTask?.cancel()
    }

    func setup() {
        guard activationTask == nil else { return }

        let activations = appStateStreamFactory.stream(for: .didBecomeActive)
        activationTask = Task { [weak self] in
            for await _ in activations {
                self?.present()
            }
        }
        present()
    }

    func throttle() {
        activationTask?.cancel()
        activationTask = nil
        display.hide()
    }

    func update(to status: StackStatus) {
        apply(tracker.update(status: status))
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
            display.hide()
        case .keep:
            break
        }
    }

    func present() {
        guard activationTask != nil, let notice else { return }

        display.show(notice) { [weak self] in
            guard let self else { return }

            apply(tracker.close(notice: notice))
        }
    }
}

extension StackNoticeAudience {
    /// Testnet builds are run by testers, release builds by users.
    static var ofThisBuild: StackNoticeAudience {
        #if TESTNET_FEATURE
            .testers
        #else
            .users
        #endif
    }
}

/// Shows stack notices pinned to the top of the screen, over whatever the app presents.
@MainActor
final class StackNoticeBanner: StackNoticeBannerProtocol {
    private let application: UIApplication
    private var window: TopNoticeWindow?

    init(application: UIApplication) {
        self.application = application
    }

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        guard let windowScene = application.foregroundWindowScene else { return }

        if window?.windowScene !== windowScene {
            window = TopNoticeWindow(windowScene: windowScene)
        }
        window?.show(StackNoticeView(notice: notice, onClose: onClose))
    }

    func hide() {
        window?.hide()
    }
}
