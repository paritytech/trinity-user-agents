import FoundationExt
import TrUAPIHost
import UIKit

/// Takes the states the core lists from each status of the stack it runs.
@MainActor
protocol StackNoticePresenting: AnyObject, Sendable {
    /// Takes the states of the latest status, the most serious first.
    func update(to notices: [StackNotice])
}

/// Where a stack notice appears.
@MainActor
protocol StackNoticeDisplaying: AnyObject {
    /// Shows `notice` until ``hide()``.
    func show(_ notice: StackNotice, onClose: @escaping () -> Void)
    func hide()
}

/// Shows the most serious state of the stack the core runs that this build shows the user. One presenter serves
/// the whole process, so a runtime built again does not show a second banner or bring back one the user closed. A
/// notice the user closed stays closed until the app is launched again.
@MainActor
final class StackNoticePresenter: StackNoticePresenting {
    #if TESTNET_FEATURE
        private static let isTestnetBuild = true
    #else
        private static let isTestnetBuild = false
    #endif

    static let shared = StackNoticePresenter(
        display: StackNoticeBanner(application: .shared),
        showsOperatorNotices: isTestnetBuild
    )

    private let display: StackNoticeDisplaying
    private let showsOperatorNotices: Bool
    private var current: StackNotice?
    private var closed: Set<StackNotice> = []

    /// `showsOperatorNotices` shows what only the stack's operator can change: a stack that has shut down, chains
    /// out of service and a misconfigured stack. Testnet builds show them, so testers can tell why the app fails.
    /// Release builds leave them out, since the user can do nothing about them.
    init(display: StackNoticeDisplaying, showsOperatorNotices: Bool) {
        self.display = display
        self.showsOperatorNotices = showsOperatorNotices
    }

    func update(to notices: [StackNotice]) {
        let notice = notices.first(where: shows)
        guard notice != current else { return }
        current = notice

        guard let notice, !closed.contains(notice) else {
            display.hide()
            return
        }

        display.show(notice) { [weak self] in
            self?.close(notice)
        }
    }
}

private extension StackNoticePresenter {
    func shows(_ notice: StackNotice) -> Bool {
        switch notice {
        case .stale, .restartRequired:
            true
        case .expired, .chainsOutOfService, .misconfigured:
            showsOperatorNotices
        }
    }

    func close(_ notice: StackNotice) {
        closed.insert(notice)
        display.hide()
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
