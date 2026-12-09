import FoundationExt
import TrUAPIHost
import UIKit

/// Takes each status of the stack the core runs.
@MainActor
protocol StackNoticePresenting: AnyObject, Sendable {
    func update(to status: StackStatus)
}

/// Where a stack notice appears.
@MainActor
protocol StackNoticeDisplaying: AnyObject {
    /// Shows `notice` until ``hide()``.
    func show(_ notice: StackNotice, onClose: @escaping () -> Void)
    func hide()
}

/// Shows the state of the stack the core runs, as the core's tracker decides from each status. One presenter
/// serves the whole process, so a runtime built again does not show a second banner or bring back one the user
/// closed.
@MainActor
final class StackNoticePresenter: StackNoticePresenting {
    static let shared = StackNoticePresenter(
        display: StackNoticeBanner(application: .shared),
        tracker: StackNoticeTracker(audience: .ofThisBuild)
    )

    private let display: StackNoticeDisplaying
    private let tracker: StackNoticeTracker

    init(display: StackNoticeDisplaying, tracker: StackNoticeTracker) {
        self.display = display
        self.tracker = tracker
    }

    func update(to status: StackStatus) {
        apply(tracker.update(status: status))
    }
}

private extension StackNoticePresenter {
    func apply(_ change: StackNoticeChange) {
        switch change {
        case let .show(notice):
            display.show(notice) { [weak self] in
                guard let self else { return }

                apply(tracker.close(notice: notice))
            }
        case .hide:
            display.hide()
        case .keep:
            break
        }
    }
}

extension StackNoticeAudience {
    /// Testnet builds are run by testers. Release builds are run by users, and Safetynet shows what Release ships.
    static var ofThisBuild: StackNoticeAudience {
        #if TESTNET_FEATURE && !SAFETYNET
            .testers
        #else
            .users
        #endif
    }
}

/// Shows stack notices pinned to the top of the screen, over whatever the app presents.
///
/// The core reports a status only when it changes, so the banner puts its notice back each time the app becomes
/// active: a notice that came while no scene was connected, or whose scene the system has since disconnected,
/// still reaches the user.
@MainActor
final class StackNoticeBanner: StackNoticeDisplaying {
    private let application: UIApplication
    private var window: TopNoticeWindow?
    private var content: StackNoticeView?

    init(
        application: UIApplication,
        appStateStreamFactory: ApplicationStateStreamFactory = ApplicationStateStreamFactory()
    ) {
        self.application = application

        let activations = appStateStreamFactory.stream(for: .didBecomeActive)
        Task { [weak self] in
            for await _ in activations {
                guard let self else { return }

                present()
            }
        }
    }

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        content = StackNoticeView(notice: notice, onClose: onClose)
        present()
    }

    func hide() {
        content = nil
        window?.hide()
    }
}

private extension StackNoticeBanner {
    func present() {
        guard let content, let windowScene = foregroundWindowScene() else { return }

        if window?.windowScene !== windowScene {
            window = TopNoticeWindow(windowScene: windowScene)
        }
        window?.show(content)
    }

    func foregroundWindowScene() -> UIWindowScene? {
        let scenes = application.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
