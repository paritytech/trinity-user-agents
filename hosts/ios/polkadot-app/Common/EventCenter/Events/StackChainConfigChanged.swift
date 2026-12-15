import Foundation
import EventCenter

/// The core read facts that change the chain config `StackServices.chainConfig(config:databaseDirectory:)` writes.
struct StackChainConfigChanged: EventProtocol {
    func accept(visitor: EventVisitorProtocol) {
        (visitor as? AppEventVisiting)?.processStackChainConfigChanged(event: self)
    }
}
