import Foundation
import TrUAPIHost
import UIKit

/// Shows the providers' own screens the core presents: an App route in the
/// provider's page, or an external page in one the host owns.
@MainActor
final class FundingProviderScreenPresenter {
    private let service: FundingServiceProtocol
    private let environment: FundingOverlayEnvironment
    private var screens: [String: FundingProviderScreenController] = [:]
    private var pages: [String: FundingWebPageController] = [:]

    init(service: FundingServiceProtocol, environment: FundingOverlayEnvironment) {
        self.service = service
        self.environment = environment
    }

    /// Shows `screen`, answering the core once it is gone.
    func present(_ screen: FundingProviderScreen) async {
        switch screen.target {
        case let .app(route):
            await presentApp(screen, route: route)
        case let .page(url, returnUrl):
            presentPage(screen, url: url, returnUrl: returnUrl)
        }
    }

    /// The provider is done with its screens for session `entryId`: takes
    /// them down, then calls `shown` when one was on screen.
    func close(entryId: String, shown: @escaping () -> Void) {
        if let screen = screens.removeValue(forKey: entryId) {
            let wasShown = screen.presentingViewController != nil
            screen.finish(.closed, dismissed: { if wasShown { shown() } })
        }
        if let page = pages.removeValue(forKey: entryId) {
            let wasShown = page.presentingViewController != nil
            page.finish(.closed, dismissed: { if wasShown { shown() } })
        }
    }
}

private extension FundingProviderScreenPresenter {
    func presentApp(_ screen: FundingProviderScreen, route: String) async {
        let brand = await environment.branding.brand(for: screen.providerId)
        guard let page = environment.providerPage(providerId: screen.providerId, route: route, title: brand.name) else {
            service.answer(screen: screen.id, with: .dismissed)
            return
        }

        let controller = FundingProviderScreenController(
            providerId: screen.providerId,
            page: page,
            showsSentFunds: screen.awaitsUserTransfer
        ) { [weak self] outcome in
            self?.finished(screen, with: outcome)
        }
        screens[screen.entryId] = controller
        environment.present(controller) { controller.finish(.dismissed) }
    }

    func presentPage(_ screen: FundingProviderScreen, url: String, returnUrl: String?) {
        guard let pageURL = URL(string: url) else {
            service.answer(screen: screen.id, with: .dismissed)
            return
        }

        let controller = FundingWebPageController(
            providerId: screen.providerId,
            url: pageURL,
            returnURL: returnUrl.flatMap(URL.init(string:))
        ) { [weak self] outcome in
            self?.finished(screen, with: outcome)
        }
        pages[screen.entryId] = controller
        environment.present(controller) { controller.finish(.dismissed) }
    }

    func finished(_ screen: FundingProviderScreen, with outcome: FundingFrameOutcome) {
        if screens[screen.entryId]?.providerId == screen.providerId { screens[screen.entryId] = nil }
        if pages[screen.entryId]?.providerId == screen.providerId { pages[screen.entryId] = nil }
        service.answer(screen: screen.id, with: outcome)
    }
}
