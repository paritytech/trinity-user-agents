import Foundation
import PolkadotUI
import Products
import UIKit
import UIKitExt

@MainActor
final class SPAPresenter {
    weak var view: SPAViewProtocol?
    let interactor: SPAInteractorInputProtocol
    let wireframe: SPAWireframeProtocol
    let configuration: SPAConfiguration
    let hostProvider: ProductHostProviding

    private let connectionStatusViewModel = ConnectionStatusSheetViewModel()

    init(
        interactor: SPAInteractorInputProtocol,
        wireframe: SPAWireframeProtocol,
        configuration: SPAConfiguration,
        hostProvider: ProductHostProviding
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
        self.configuration = configuration
        self.hostProvider = hostProvider
    }
}

extension SPAPresenter: SPAPresenterProtocol {
    func setup(engine: JSEngineProtocol) {
        view?.showLoading()
        interactor.setup(engine: engine)
    }

    func didTapMoreButton() {
        var actions: [SPAMoreAction] = []

        if hasChatEntry() {
            actions.append(
                SPAMoreAction(
                    icon: .iconChatBubble,
                    title: String(localized: .spaActionOpenChat),
                    isEnabled: true,
                    handler: { [weak self] in self?.didTapOpenChat() }
                )
            )
        }

        actions.append(
            SPAMoreAction(
                icon: .iconRefresh,
                title: String(localized: .spaActionRefresh),
                isEnabled: true,
                handler: { [weak self] in self?.didTapRefresh() }
            )
        )

        if hasShareLink() {
            actions.append(
                SPAMoreAction(
                    icon: .iconShare,
                    title: String(localized: .spaActionShare),
                    isEnabled: true,
                    handler: { [weak self] in self?.didTapShare() }
                )
            )
        }

        wireframe.showMoreActions(
            from: view,
            actions: actions,
            closeTitle: String(localized: .spaActionClose)
        )
    }

    func didTapClose() {
        if configuration.presentation == .fullScreen {
            wireframe.dismiss(view: view)
            return
        }

        guard let browserTabId = configuration.browserTabId else { return }

        wireframe.close(tabId: browserTabId)
    }

    func didTapRefresh() {
        interactor.reloadLatestBuild()
    }

    func didBecomeVisible() {
        interactor.checkForNewBuild()
    }

    func hasChatEntry() -> Bool {
        interactor.hasChatEntry()
    }

    func didTapOpenChat() {
        interactor.openChat()
    }

    func hasShareLink() -> Bool {
        hostProvider.shareURL(for: configuration.page.host) != nil
    }

    func didTapShare() {
        guard let url = hostProvider.shareURL(for: configuration.page.host) else {
            return
        }
        wireframe.shareURL(url, from: view)
    }

    func didTapStatusButton() {
        wireframe.showNetworks(connectionStatusViewModel, from: view)
    }

    func didInterceptNavigation(to url: URL) {
        guard let productHost = hostProvider.host(url: url) else { return }

        wireframe.showProductSPA(from: view, productHost: productHost)
    }

    func didRequestDeeplink(_ url: URL) {
        wireframe.openDeeplink(url)
    }

    func didUpdateWebViewTitle(_ title: String) {
        view?.updateTitle(title)
    }
}

extension SPAPresenter: SPAInteractorOutputProtocol {
    func didRequestNavigation(to url: URL) {
        view?.hideLoading()
        view?.navigate(to: url)
    }

    func didRequestReload() {
        view?.reload()
    }

    func didRestartLoading() {
        view?.showLoading()
    }

    func didPrepareChat(chatId: Chat.Id) {
        wireframe.openChat(from: view, chatId: chatId)
    }

    func didUpdateLoadPhase(_ phase: ProductLoadPhase) {
        view?.updateLoadPhase(phase)
    }

    func didReceiveChainStatus(_ rows: [ChainConnectionStatusViewModel]) {
        view?.showChainStatus(rows)
        connectionStatusViewModel.rows = rows
    }

    func didFail(error: Error) {
        let content = wireframe.errorContent(from: error) ?? ErrorContent(
            title: String(localized: .Common.error),
            message: String(localized: .Common.errorMessage)
        )

        view?.showLoadFailure(content)
    }
}
