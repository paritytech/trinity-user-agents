import Foundation
import Products
import UIKitExt
@testable import polkadot_app

@MainActor
final class MockNavigationRouter: ProductsNavigationRouting {
    var openedURL: URL?
    var navigatedPage: ProductPage?
    var openedNotificationSettings = false
    var errorToThrow: Error?

    func setPresentationView(_: ControllerBackedProtocol) {}

    var isReady: Bool { false }

    func present(
        view _: ControllerBackedProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> ProductPresentationCancellation {
        onDrop()
        return .none
    }

    func navigateTo(destination: ProductPage) async throws {
        if let error = errorToThrow { throw error }
        navigatedPage = destination
    }

    func openExternalURL(_ url: URL) async throws {
        if let error = errorToThrow { throw error }
        openedURL = url
    }

    func openNotificationSettings() async throws {
        if let error = errorToThrow { throw error }
        openedNotificationSettings = true
    }
}
