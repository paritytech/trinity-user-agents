import Foundation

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

    func didReceive(installationId: String) {
        content.installationId = installationId
        provideContent()
    }

    func didReceive(flags: [RemoteConfigFlag]) {
        content.flags = flags
        provideContent()
    }
}

extension DebugFeatureFlagsPresenter {
    private func provideContent() {
        let sections = DebugFeatureFlagsViewModel.makeSections(
            content: content,
            onCopyInstallationId: { [weak self] in self?.copyInstallationId() },
            onToggle: { [weak self] flag, value in self?.interactor.save(value: value, for: flag) }
        )

        view?.applyContent(sections)
    }

    private func copyInstallationId() {
        guard let view, let installationId = content.installationId else { return }

        wireframe.copyString(from: view, stringToCopy: installationId)
    }
}
