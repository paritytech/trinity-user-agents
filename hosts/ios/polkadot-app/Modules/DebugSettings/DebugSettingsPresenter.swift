import Foundation
import UIKit
import UIKitExt

final class DebugSettingsPresenter {
    weak var view: DebugSettingsViewProtocol?

    let wireframe: DebugSettingsWireframeProtocol
    let interactor: DebugSettingsInteractorInputProtocol
    let shareActivityPresenter: ShareActivityPresenting
    let emailComposePresenter: EmailComposePresenting

    init(
        interactor: DebugSettingsInteractorInputProtocol,
        wireframe: DebugSettingsWireframeProtocol,
        shareActivityPresenter: ShareActivityPresenting,
        emailComposePresenter: EmailComposePresenting
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
        self.shareActivityPresenter = shareActivityPresenter
        self.emailComposePresenter = emailComposePresenter
    }
}

extension DebugSettingsPresenter: DebugSettingsPresenterProtocol {
    func setup() {
        interactor.setup()
    }

    func clearBackup() {
        interactor.clearBackup()
    }

    func clearReferral() {
        interactor.clearReferral()
    }

    func clearJWTToken() {
        interactor.clearJWTToken()
    }

    func shareLogs() {
        guard let draft = interactor.makeLogsDraft() else {
            return
        }

        if emailComposePresenter.canSendMail() {
            emailComposePresenter.presentEmail(with: draft) { _ in }
        } else if let attachment = draft.attachment {
            shareActivityPresenter.share(activityItems: [attachment.url]) { _ in }
        }
    }

    func showProducts() {
        wireframe.showProducts(from: view)
    }

    func showPocketFacePreview() {
        wireframe.showPocketFacePreview(from: view)
    }

    func showPocketCards() {
        wireframe.showPocketCards(from: view)
    }

    func showDotNsBrowser() {
        wireframe.showDotNsBrowser(from: view)
    }

    func showThemeSelection() {
        wireframe.showThemeSelection(from: view)
    }

    func showFeatureFlags() {
        wireframe.showFeatureFlags(from: view)
    }

    func replaceWithRandomEntropy() {
        let alert = UIAlertController(
            title: "Replace Entropy",
            message: "This will replace the root entropy with a new random one.",
            preferredStyle: .alert
        )
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Replace", style: .destructive) { [weak self] _ in
            self?.interactor.replaceWithRandomEntropy()
        })

        view?.controller.present(alert, animated: true)
    }

    func toggleStrategyDebug() {
        interactor.toggleStrategyDebug()
    }

    /// Asks for a restart: the bot list is rebuilt when the product stream emits, which a settings
    /// write does not make it do.
    func toggleHostPlacement() {
        interactor.toggleHostPlacement()

        let viewModel = AlertPresentableViewModel(
            title: "Restart Required",
            message: "Host-placed products changed. Restart the app to rebuild the chat list.",
            actions: [
                AlertPresentableAction(title: "Restart") { [weak self] in
                    self?.interactor.restartApp()
                },
                AlertPresentableAction(title: "Cancel", style: .cancel) { [weak self] in
                    self?.interactor.toggleHostPlacement()
                }
            ]
        )

        wireframe.present(viewModel: viewModel, style: .alert, from: view)
    }

    func pickBundledStack() {
        let viewModel = AlertPresentableViewModel(
            title: "Run This Build's Stack?",
            message: "The app closes. Open it again to run this build's own stack. "
                + "Reminders set on an imported stack won't go off while another one runs.",
            actions: [
                AlertPresentableAction(title: "Close App") { [weak self] in
                    self?.interactor.pickBundledStack()
                },
                AlertPresentableAction(title: "Cancel", style: .cancel)
            ]
        )

        wireframe.present(viewModel: viewModel, style: .alert, from: view)
    }

    func openTrUAPIPlayground() {
        wireframe.showTrUAPIPlayground(from: view)
    }

    #if DEBUG
        func openDevServer() {
            wireframe.showDevServer(from: view)
        }
    #endif

    func resetTips() {
        interactor.resetTips()

        let viewModel = AlertPresentableViewModel(
            title: "Restart Required",
            message: "Tips reset on the next launch. Restart the app to see them again.",
            actions: [
                AlertPresentableAction(title: "Restart") { [weak self] in
                    self?.interactor.restartApp()
                },
                AlertPresentableAction(title: "Later", style: .cancel)
            ]
        )

        wireframe.present(viewModel: viewModel, style: .alert, from: view)
    }
}

extension DebugSettingsPresenter: DebugSettingsInteractorOutputProtocol {
    func didReceive(canClearBackup: Bool) {
        view?.didReceive(canClearBackup: canClearBackup)
    }

    func didReceive(canClearReferral: Bool) {
        view?.didReceive(canClearReferral: canClearReferral)
    }

    func didReceive(hasJWTToken: Bool) {
        view?.didReceive(hasJWTToken: hasJWTToken)
    }

    func didReceive(strategyDebugEnabled: Bool) {
        view?.didReceive(strategyDebugEnabled: strategyDebugEnabled)
    }

    func didReceive(hostPlacementEnabled: Bool) {
        view?.didReceive(hostPlacementEnabled: hostPlacementEnabled)
    }

    func didReceive(stackPick: StackPick) {
        view?.didReceive(stackPick: stackPick)
    }
}
