import Foundation

@MainActor
enum PolkadotSignInViewFactory {
    static func createView(
        serviceCoordinator: ServiceCoordinatorProtocol,
        url: URL,
        onResult: ((PolkadotSignInResult) -> Void)? = nil
    ) -> PolkadotSignInViewProtocol? {
        let interactor = PolkadotSignInInteractor(
            pairedHosts: serviceCoordinator.pairedHosts,
            localNetworkPermissionService: LocalNetworkPermissionService.shared,
            url: url
        )
        let wireframe = PolkadotSignInWireframe(onResult: onResult)

        let presenter = PolkadotSignInPresenter(
            interactor: interactor,
            wireframe: wireframe
        )
        let view = PolkadotSignInViewController(presenter: presenter)

        presenter.view = view
        interactor.presenter = presenter

        BottomSheetViewFacade.setupBottomSheet(from: view.controller, preferredHeight: nil)

        return view
    }
}
