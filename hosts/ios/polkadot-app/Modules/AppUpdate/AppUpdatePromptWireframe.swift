import SwiftUI
import UIKit

@MainActor
final class AppUpdatePromptWireframe: AppUpdatePromptWireframeProtocol {
    private let window: PromptWindow
    private let application: UIApplication

    init(windowScene: UIWindowScene, application: UIApplication) {
        window = PromptWindow(windowScene: windowScene)
        self.application = application
    }

    func show(_ prompt: AppUpdatePrompt, onLater: @escaping () -> Void) {
        window.show(UIHostingController(rootView: AppUpdatePromptView(
            prompt: prompt,
            onUpdate: { [application] url in application.open(url) },
            onLater: onLater
        )))
    }

    func hide() {
        window.hide()
    }
}
