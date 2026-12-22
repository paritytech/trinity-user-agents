import Foundation

/// Whether the app has what its features need to start. Their accessors trap without it.
enum LaunchReadiness: Equatable {
    case ready
    case missingRemoteConfig
    case missingStackServices
}

extension SequentialDecisionResolver<LaunchReadiness> {
    static func launchReadiness(
        appliedConfigReader: @escaping () -> RemoteAppConfig? = { AppConfigProvider.shared.getRemoteConfig() },
        stackServices: StackServicesStoreProtocol = StackServicesStore.shared
    ) -> Self {
        Self(
            gates: [
                RootGate.RemoteConfig(appliedConfigReader: appliedConfigReader),
                RootGate.StackServices(store: stackServices)
            ],
            fallback: .ready
        )
    }
}
