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

    func search(_ query: String) {
        content.query = query
        provideContent()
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

    func didReceive(states: [CoreRemoteConfigState]) {
        content.states = states
        provideContent()
    }
}

extension DebugFeatureFlagsPresenter {
    private func provideContent() {
        let sections = DebugFeatureFlagsViewModel.makeSections(
            content: content,
            onCopyFirebaseInstallationId: { [weak self] in self?.copyFirebaseInstallationId() },
            onSave: { [weak self] key, value in self?.interactor.save(value: value, for: key) },
            onEdit: { [weak self] edit, onSave in
                self?.wireframe.showValueEditor(edit, from: self?.view, onSave: onSave)
            }
        )

        view?.applyContent(sections)
    }

    private func copyFirebaseInstallationId() {
        guard let view, let firebaseInstallationId = content.firebaseInstallationId else { return }

        wireframe.copyString(from: view, stringToCopy: firebaseInstallationId)
    }
}
