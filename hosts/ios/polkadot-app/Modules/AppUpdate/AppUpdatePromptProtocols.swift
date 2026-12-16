import Foundation

@MainActor
protocol AppUpdatePromptWireframeProtocol: AnyObject {
    func show(_ prompt: AppUpdatePrompt, onLater: @escaping () -> Void)
    func hide()
}
