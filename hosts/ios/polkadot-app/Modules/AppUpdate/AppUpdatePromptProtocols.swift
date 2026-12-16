import Foundation

@MainActor
protocol AppUpdatePromptWireframeProtocol: AnyObject {
    func show(_ prompt: AppUpdatePrompt, onLater: @escaping () -> Void)
    func hide()
}

@MainActor
protocol AppUpdatePromptInteractorInputProtocol: AnyObject {
    func setup()
}

@MainActor
protocol AppUpdatePromptInteractorOutputProtocol: AnyObject {
    func didReceive(prompt: AppUpdatePrompt)
}
