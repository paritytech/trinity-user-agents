import Foundation
import Testing

@testable import polkadot_app

@Suite("Root view model factory")
struct RootViewModelFactoryTests {
    /// The TLD comes from the bundled stack, which is opened once per process, so a retry in the
    /// same launch gets the same failure. The screen must not offer one.
    @Test("the TLD failure offers no retry")
    func tldFailureHasNoAction() {
        let viewModel = RootViewModelFactory().makeFailure(kind: .configuration(.tld))

        #expect(viewModel == .failed(RootViewLayout.ViewModel.Issue(
            title: String(localized: .rootInitFailureTldTitle),
            subtitle: String(localized: .rootInitFailureTldSubtitle),
            actionTitle: nil
        )))
    }
}
