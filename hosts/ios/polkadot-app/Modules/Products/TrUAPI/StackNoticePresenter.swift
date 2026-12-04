import TrUAPIHost
import UIKit

/// Where a stack notice appears.
@MainActor
protocol StackNoticeDisplaying: AnyObject {
    func show(_ notice: StackNotice, onClose: @escaping () -> Void)
    func hide()
}

/// Shows the state of the stack the core runs that the user needs to know, as the core picks it from each
/// status. One presenter serves the whole process, so a runtime built again does not show a second banner or
/// bring back one the user closed. A notice the user closed stays closed until the app is launched again.
@MainActor
final class StackNoticePresenter {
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
@MainActor
final class StackNoticeBanner: StackNoticeDisplaying {
    private let application: UIApplication
    private var window: TopNoticeWindow?

    init(application: UIApplication) {
        self.application = application
    }

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        guard let windowScene = foregroundWindowScene() else { return }

        let banner = window ?? TopNoticeWindow(windowScene: windowScene)
        window = banner
        banner.show(StackNoticeView(notice: notice, onClose: onClose))
    }

    func hide() {
        window?.hide()
    }
}

private extension StackNoticeBanner {
    func foregroundWindowScene() -> UIWindowScene? {
        let scenes = application.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
