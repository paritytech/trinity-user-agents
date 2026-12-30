import UIKit

/// Shows a prompt in a window above the app's own. Only another prompt window covers it. It is the key window while it
/// is up, so a screen presented from the root of `UIWindow.keyWindow` closes with it. While that root shows an alert,
/// such a screen never appears.
@MainActor
final class PromptWindow {
    private let windowScene: UIWindowScene

    private var window: UIWindow?
    private var appKeyWindow: UIWindow?

    init(windowScene: UIWindowScene) {
        self.windowScene = windowScene
    }

    func show(_ prompt: UIViewController) {
        let window = window ?? makeWindow()
        self.window = window
        window.rootViewController = prompt
        prompt.view.backgroundColor = .clear
        takeKeyboardFocus(for: window)
    }

    func hide() {
        window?.isHidden = true
        window = nil
        appKeyWindow?.makeKey()
        appKeyWindow = nil
    }
}

private extension PromptWindow {
    // A keyboard raised by the app underneath would otherwise stay above the prompt and could cover its buttons.
    func takeKeyboardFocus(for window: UIWindow) {
        guard !window.isKeyWindow else { return }

        appKeyWindow = windowScene.keyWindow
        windowScene.windows.forEach { $0.endEditing(true) }
        window.makeKeyAndVisible()
    }

    func makeWindow() -> UIWindow {
        let window = UIWindow(windowScene: windowScene)
        window.windowLevel = .alert
        window.backgroundColor = .clear
        return window
    }
}
