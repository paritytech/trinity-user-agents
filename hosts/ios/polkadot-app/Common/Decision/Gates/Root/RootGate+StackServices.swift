import Foundation

extension RootGate {
    struct StackServices: DecisionGate {
        private let launchedServicesReader: () -> LaunchedServices?

        init(launchedServicesReader: @escaping () -> LaunchedServices?) {
            self.launchedServicesReader = launchedServicesReader
        }

        func evaluate() -> LaunchReadiness? {
            launchedServicesReader() == nil ? .missingStackServices : nil
        }
    }
}
