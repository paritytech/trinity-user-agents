import Foundation

extension RootGate {
    struct StackServices: DecisionGate {
        private let store: StackServicesStoreProtocol

        init(store: StackServicesStoreProtocol) {
            self.store = store
        }

        func evaluate() -> LaunchReadiness? {
            store.services() == nil ? .missingStackServices : nil
        }
    }
}
