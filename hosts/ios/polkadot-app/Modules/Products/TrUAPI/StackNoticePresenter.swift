import FoundationExt
import TrUAPIHost
import UIKit

/// Takes the notice the core picks from each status of the stack it runs.
@MainActor
protocol StackNoticePresenting: AnyObject, Sendable {
    func update(to notice: StackNotice?)
}

/// Where a stack notice appears.
@MainActor
protocol StackNoticeDisplaying: AnyObject {
    /// Shows `notice` until ``hide()``.
    func show(_ notice: StackNotice, onClose: @escaping () -> Void)
    func hide()
}

/// Shows the state of the stack the core runs that the user needs to know, as the core picks it from each
/// status. One presenter serves the whole process, so a runtime built again does not show a second banner or
/// bring back one the user closed. A notice the user closed stays closed until the app is launched again.
@MainActor
final class StackNoticePresenter: StackNoticePresenting {
    static let shared = StackNoticePresenter(display: StackNoticeBanner(application: .shared))

    private let display: StackNoticeDisplaying
    private var current: StackNotice?
    private var closed: Set<StackNotice> = []

    init(display: StackNoticeDisplaying) {
        self.display = display
    }

    func update(to notice: StackNotice?) {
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
