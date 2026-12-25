import Foundation
import TrUAPIHost
import UIKitExt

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
            onClearOverrides: { [weak self] count in self?.confirmClearOverrides(count) },
            onSave: { [weak self] key, value in self?.interactor.save(value: value, for: key) },
            onEdit: { [weak self] edit, onSave in
                self?.wireframe.showValueEditor(edit, from: self?.view, onSave: onSave)
            }
        )

        view?.applyContent(sections)
    }

    private func confirmClearOverrides(_ count: Int) {
        let alert = AlertPresentableViewModel(
            title: count == 1 ? String(localized: "Clear 1 override?") :
                String(localized: "Clear all \(count) overrides?"),
            message: String(localized: "This device will use Firebase values or defaults. You can’t undo this."),
            actions: [
                AlertPresentableAction(title: String(localized: "Clear"), style: .destructive) { [weak self] in
                    self?.interactor.clearOverrides()
                }
            ],
            closeActionTitle: String(localized: "Cancel")
        )
        wireframe.present(viewModel: alert, style: .alert, from: view)
    }

    private func copyFirebaseInstallationId() {
        guard let view, let firebaseInstallationId = content.firebaseInstallationId else { return }

        wireframe.copyString(from: view, stringToCopy: firebaseInstallationId)
    }
}
