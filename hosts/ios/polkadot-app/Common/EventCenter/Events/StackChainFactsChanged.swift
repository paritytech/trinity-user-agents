import Foundation
import EventCenter

/// The result of `StackServices.chainFacts(databaseDirectory:)` changed, so the chains sync again.
struct StackChainFactsChanged: EventProtocol {
    func accept(visitor: EventVisitorProtocol) {
        (visitor as? AppEventVisiting)?.processStackChainFactsChanged(event: self)
    }
}
