import Foundation

/// Decides whether the update prompt the interactor reports is shown. "Later" lasts until the app is next launched.
@MainActor
final class AppUpdatePromptPresenter {
    private let wireframe: AppUpdatePromptWireframeProtocol
    private let interactor: AppUpdatePromptInteractorInputProtocol

    private var dismissedLatestBuild: UInt64?
    private var shownPrompt = AppUpdatePrompt.none

    init(wireframe: AppUpdatePromptWireframeProtocol, interactor: AppUpdatePromptInteractorInputProtocol) {
        self.wireframe = wireframe
        self.interactor = interactor
    }

    func setup() {
        interactor.setup()
    }
}

extension AppUpdatePromptPresenter: AppUpdatePromptInteractorOutputProtocol {
    func didReceive(prompt offered: AppUpdatePrompt) {
        let prompt = isDismissed(offered) ? .none : offered
        guard prompt != shownPrompt else { return }
        shownPrompt = prompt

        guard prompt != .none else {
            wireframe.hide()
            return
        }

        wireframe.show(prompt, onLater: { [weak self] in self?.dismiss(prompt) })
    }
}

private extension AppUpdatePromptPresenter {
    func isDismissed(_ prompt: AppUpdatePrompt) -> Bool {
        guard case let .recommended(latestBuild, _) = prompt else { return false }
        return latestBuild == dismissedLatestBuild
    }

    func dismiss(_ prompt: AppUpdatePrompt) {
        guard case let .recommended(latestBuild, _) = prompt else { return }
        dismissedLatestBuild = latestBuild
        didReceive(prompt: prompt)
    }
}
