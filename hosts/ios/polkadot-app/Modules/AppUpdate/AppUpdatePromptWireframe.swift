import SwiftUI
import UIKit

/// Shows the update prompt in a window above the app's own, so nothing the app presents later can cover a
/// required update.
@MainActor
final class AppUpdatePromptWireframe: AppUpdatePromptWireframeProtocol {
    private let windowScene: UIWindowScene
    private let application: UIApplication

    private var window: UIWindow?
    private var appKeyWindow: UIWindow?

    init(windowScene: UIWindowScene, application: UIApplication) {
        self.windowScene = windowScene
        self.application = application
    }

    func show(_ prompt: AppUpdatePrompt, onLater: @escaping () -> Void) {
        let window = window ?? makeWindow()
        self.window = window
        window.rootViewController = UIHostingController(rootView: AppUpdatePromptView(
            prompt: prompt,
            onUpdate: { [application] url in application.open(url) },
            onLater: onLater
        ))
        window.rootViewController?.view.backgroundColor = .clear
        takeKeyboardFocus(for: window)
    }

    func hide() {
        window?.isHidden = true
        window = nil
        appKeyWindow?.makeKey()
        appKeyWindow = nil
    }
}

private extension AppUpdatePromptWireframe {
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
