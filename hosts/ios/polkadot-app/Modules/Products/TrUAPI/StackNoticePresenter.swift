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
    nonisolated static let shared = StackNoticePresenter(display: StackNoticeBanner())

    // Set once in the nonisolated init and only used from MainActor-isolated methods.
    private nonisolated(unsafe) let display: StackNoticeDisplaying
    private var current: StackNotice?
    private var closed: Set<StackNotice> = []

    nonisolated init(display: StackNoticeDisplaying) {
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

/// Shows stack notices pinned to the top of the screen, over whatever the app presents. A notice raised while
/// the app has no window scene, as in a background launch, shows once one activates.
@MainActor
final class StackNoticeBanner: StackNoticeDisplaying {
    private var window: TopNoticeWindow?
    private var sceneWait: Task<Void, Never>?

    nonisolated init() {}

    func show(_ notice: StackNotice, onClose: @escaping () -> Void) {
        sceneWait?.cancel()

        guard let windowScene = foregroundWindowScene() else {
            sceneWait = Task { [weak self] in
                for await _ in NotificationCenter.default.notifications(named: UIScene.didActivateNotification) {
                    self?.show(notice, onClose: onClose)
                    return
                }
            }
            return
        }

        let banner = window ?? TopNoticeWindow(windowScene: windowScene)
        window = banner
        banner.show(StackNoticeView(notice: notice, onClose: onClose))
    }

    func hide() {
        sceneWait?.cancel()
        window?.hide()
    }
}

private extension StackNoticeBanner {
    func foregroundWindowScene() -> UIWindowScene? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
