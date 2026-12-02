import Foundation
import TrUAPIHost
@testable import polkadot_app

final class MockConfirmationPresenter: TrUAPIConfirmationPresenting, @unchecked Sendable {
    var receivedReview: UserConfirmationReview?
    var receivedRequesterName: String?
    var receivedRequesterIconUrl: URL?
    var verdictToReturn: Bool = true
    var permissionDecisionToReturn: TrUAPIPermissionDecision = .allowAlways

    func confirm(review: UserConfirmationReview, from requester: PolkadotSigningRequester) async -> Bool {
        receivedReview = review
        receivedRequesterName = requester.name
        receivedRequesterIconUrl = requester.iconUrl
        return verdictToReturn
    }

    func confirmPermission(
        review: UserConfirmationReview,
        from requester: PolkadotSigningRequester
    ) async -> TrUAPIPermissionDecision {
        receivedReview = review
        receivedRequesterName = requester.name
        receivedRequesterIconUrl = requester.iconUrl
        return permissionDecisionToReturn
    }
}
