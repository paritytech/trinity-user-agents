import UIKit

@MainActor
final class StackNoticeWireframe: StackNoticeWireframeProtocol {
    private let application: UIApplication
    private let level: UIWindow.Level
    private var window: TopNoticeWindow?

    init(application: UIApplication, level: UIWindow.Level = TopNoticeWindow.defaultLevel) {
        self.application = application
        self.level = level
    }

    func show(_ message: LocalizedStringResource, onClose: @escaping () -> Void) {
        guard let windowScene = application.foregroundWindowScene else { return }

        if window?.windowScene !== windowScene {
            window = TopNoticeWindow(windowScene: windowScene)
            window?.windowLevel = level
        }
        window?.show(StackNoticeView(message: message, onClose: onClose))
    }

    func hide() {
        window?.hide()
    }
}
