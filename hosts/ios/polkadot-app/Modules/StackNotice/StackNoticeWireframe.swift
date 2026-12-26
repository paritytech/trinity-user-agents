import TrUAPIHost
import UIKit

@MainActor
final class StackNoticeWireframe: StackNoticeWireframeProtocol {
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
        window?.show(StackNoticeView(message: notice.message, onClose: onClose))
    }

    func hide() {
        window?.hide()
    }
}
