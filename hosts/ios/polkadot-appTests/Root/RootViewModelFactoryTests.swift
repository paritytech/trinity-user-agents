import Foundation
import Testing

@testable import polkadot_app

@Suite("Root view model factory")
struct RootViewModelFactoryTests {
    /// The app reads the stack's services once per launch and keeps the result, a failed read included, so a
    /// retry in the same launch gets the same failure. The screen must not offer one.
    @Test("the services failure offers no retry")
    func servicesFailureHasNoAction() {
        let viewModel = RootViewModelFactory().makeFailure(kind: .configuration(.services))

        #expect(viewModel == .failed(RootViewLayout.ViewModel.Issue(
            title: String(localized: .rootInitFailureServicesTitle),
            subtitle: String(localized: .rootInitFailureServicesSubtitle),
            actionTitle: nil
        )))
    }
}
