import Foundation
import EventCenter

/// The result of `StackServices.chainConfig(config:databaseDirectory:)` may have changed, so the chains sync again.
struct StackChainConfigChanged: EventProtocol {
    func accept(visitor: EventVisitorProtocol) {
        (visitor as? AppEventVisiting)?.processStackChainConfigChanged(event: self)
    }
}
