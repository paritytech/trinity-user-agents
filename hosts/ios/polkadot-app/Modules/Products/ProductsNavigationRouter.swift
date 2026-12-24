import UIKit
import Products
import UIKitExt

@MainActor
final class ProductsNavigationRouter: ProductsNavigationRouting, WebPresentable {
    private let anchor = ProductsRouter()
    // Set once in the nonisolated init and only used from MainActor-isolated methods.
    private nonisolated(unsafe) let deepLinkHandler: DeferredLinkHandling
    private let deeplinkMatcher: AppDeeplinkMatching

    nonisolated init(
        deepLinkHandler: DeferredLinkHandling = DeferredLinkHandler.shared,
        deeplinkMatcher: AppDeeplinkMatching = AppDeeplinkMatcher()
    ) {
        self.deepLinkHandler = deepLinkHandler
        self.deeplinkMatcher = deeplinkMatcher
    }

    func setPresentationView(_ view: ControllerBackedProtocol) {
        anchor.setPresentationView(view)
    }

    var isReady: Bool {
        anchor.isReady
    }

    func present(
        view: ControllerBackedProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> ProductPresentationCancellation {
        anchor.present(view: view, onDrop: onDrop)
    }

    func navigateTo(destination: ProductPage) async throws {
        guard isReady else {
            throw ProductNativeApiError.navigationForbidden
        }

        UIApplication.shared.mainTabBarController?.openProduct(page: destination)
    }

    func openExternalURL(_ url: URL) async throws {
        guard isReady else {
            throw ProductNativeApiError.navigationForbidden
        }

        if deeplinkMatcher.isAppDeeplink(url) {
            deepLinkHandler.handle(with: url)
            return
        }

        guard let scheme = url.scheme?.lowercased() else { return }

        if supportedSafariScheme.contains(scheme), let view = anchor.presentationView {
            showWeb(url: url, from: view, style: WebPresentableStyle(mode: .modal(.fullScreen)))
        } else {
            _ = await UIApplication.shared.open(url)
        }
    }

    // No isReady guard: a worker with no chat on screen has no presentation view, and the system settings need none.
    func openNotificationSettings() async throws {
        guard
            let url = URL(string: UIApplication.openNotificationSettingsURLString),
            await UIApplication.shared.open(url)
        else {
            throw ProductNativeApiError.navigationForbidden
        }
    }
}

@MainActor
final class ForbiddenNavigationRouter: ProductsNavigationRouting {
    nonisolated init() {}

    func setPresentationView(_: ControllerBackedProtocol) {
        // Navigation is forbidden in this context; there is nothing to anchor.
    }

    var isReady: Bool { false }

    func present(
        view _: ControllerBackedProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> ProductPresentationCancellation {
        onDrop()
        return .none
    }

    func navigateTo(destination _: ProductPage) async throws {
        throw ProductNativeApiError.navigationForbidden
    }

    func openExternalURL(_: URL) async throws {
        throw ProductNativeApiError.navigationForbidden
    }

    func openNotificationSettings() async throws {
        throw ProductNativeApiError.navigationForbidden
    }
}
