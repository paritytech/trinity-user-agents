import Foundation
import TrUAPIHost
@testable import polkadot_app

final class MockConfirmationPresenter: TrUAPIConfirmationPresenting, @unchecked Sendable {
    var receivedReview: UserConfirmationReview?
    var verdictToReturn: Bool = true
    var permissionDecisionToReturn: TrUAPIPermissionDecision = .allowAlways

    func confirm(review: UserConfirmationReview) async -> Bool {
        receivedReview = review
        return verdictToReturn
    }

    func confirmPermission(review: UserConfirmationReview) async -> TrUAPIPermissionDecision {
        receivedReview = review
        return permissionDecisionToReturn
    }
}
