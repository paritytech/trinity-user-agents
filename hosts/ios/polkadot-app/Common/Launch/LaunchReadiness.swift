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
        launchedServicesReader: @escaping () -> LaunchedServices? = { TrUAPIBundledStack.openedServices }
    ) -> Self {
        Self(
            gates: [
                RootGate.RemoteConfig(appliedConfigReader: appliedConfigReader),
                RootGate.StackServices(launchedServicesReader: launchedServicesReader)
            ],
            fallback: .ready
        )
    }
}
