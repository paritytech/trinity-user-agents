import Foundation
import os
import TrUAPIHost
@testable import polkadot_app

/// Counts the cores it is handed. Keeps none, so a core built in a test ends with the test.
final class RecordingFundingHandler: FundingCoreEventHandling {
    private let attached = OSAllocatedUnfairLock(initialState: 0)

    var attachCount: Int { attached.withLock { $0 } }

    func attach(runtime _: FundingRuntime) {
        attached.withLock { $0 += 1 }
    }

    func detach() {}

    func presentFunding(
        intent _: String,
        direction _: FundingDirection,
        amount _: U128?
    ) async -> FundingPresentOutcome {
        .dismissed
    }

    func presentProviderFrame(
        providerId _: ProductId,
        intent _: String,
        target _: FundingFrameTarget
    ) async -> FundingFrameOutcome {
        .dismissed
    }

    func providerFrameRequested(intent _: String, providerId _: ProductId) {}
    func closeProviderFrame(providerId _: ProductId, intent _: String) {}
    func fundingChanged(intent _: String, kind _: FundingChangeKind) {}
    func workerCrashing(productId _: ProductId) {}
}
