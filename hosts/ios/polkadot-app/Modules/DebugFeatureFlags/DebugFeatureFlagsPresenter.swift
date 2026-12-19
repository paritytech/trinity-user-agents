import Foundation
import TrUAPIHost

@MainActor
final class DebugFeatureFlagsPresenter {
    weak var view: DebugFeatureFlagsViewProtocol?

    private let wireframe: DebugFeatureFlagsWireframeProtocol
    private let interactor: DebugFeatureFlagsInteractorInputProtocol

    private var content = DebugFeatureFlagsViewModel.Content()

    init(
        interactor: DebugFeatureFlagsInteractorInputProtocol,
        wireframe: DebugFeatureFlagsWireframeProtocol
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
    }
}

extension DebugFeatureFlagsPresenter: DebugFeatureFlagsPresenterProtocol {
    func setup() {
        interactor.setup()
    }
}

extension DebugFeatureFlagsPresenter: DebugFeatureFlagsInteractorOutputProtocol {
    func didReceive(environment: String) {
        content.environment = environment
        provideContent()
    }

    func didReceive(firebaseInstallationId: String) {
        content.firebaseInstallationId = firebaseInstallationId
        provideContent()
    }

    func didReceive(flags: [CoreFlagState]) {
        content.flags = flags
        provideContent()
    }
}

extension DebugFeatureFlagsPresenter {
    private func provideContent() {
        let sections = DebugFeatureFlagsViewModel.makeSections(
            content: content,
            onCopyFirebaseInstallationId: { [weak self] in self?.copyFirebaseInstallationId() },
            onToggle: { [weak self] flag, value in self?.interactor.save(value: value, for: flag) }
        )

        view?.applyContent(sections)
    }

    private func copyFirebaseInstallationId() {
        guard let view, let firebaseInstallationId = content.firebaseInstallationId else { return }

        wireframe.copyString(from: view, stringToCopy: firebaseInstallationId)
    }
}
