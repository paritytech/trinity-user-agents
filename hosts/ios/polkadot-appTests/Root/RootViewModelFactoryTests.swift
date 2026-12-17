import Foundation
import Testing

@testable import polkadot_app

@Suite("Root view model factory")
struct RootViewModelFactoryTests {
    /// A failed services read is kept for the launch and a retry would fail the same way, so the screen offers none.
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
