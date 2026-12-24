import Foundation

extension RootGate {
    struct RemoteConfig: DecisionGate {
        private let appliedConfigReader: () -> RemoteAppConfig?

        init(appliedConfigReader: @escaping () -> RemoteAppConfig?) {
            self.appliedConfigReader = appliedConfigReader
        }

        func evaluate() -> LaunchReadiness? {
            appliedConfigReader()?.isValid == true ? nil : .missingRemoteConfig
        }
    }
}
