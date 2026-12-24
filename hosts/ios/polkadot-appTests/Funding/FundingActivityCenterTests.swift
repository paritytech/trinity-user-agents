import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
@testable import polkadot_app

@MainActor
struct FundingActivityCenterTests {
    /// The service outlives Dashboard sessions, so a center left following would pile up with each one.
    @Test
    func aReleasedCenterStopsFollowingTheSessions() async throws {
        let service = MockFundingService()
        var center: FundingActivityCenter? = FundingActivityCenter(service: service, logger: MockLogger())
        center?.refresh()
        try await withTimeout(.hangGuard) { await service.changes.wait { service.listFollows == 1 } }

        center = nil

        try await withTimeout(.hangGuard) { await service.changes.wait { service.endedListFollows == 1 } }
    }
}
