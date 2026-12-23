import TrUAPIHost

extension TrUAPIInstallationStatus {
    init(_ saved: SavedInstallationStatus?) {
        switch saved {
        case .none:
            self = .unknown
        case .active:
            self = .active
        case let .inactive(installation):
            self = .inactive(active: TrUAPIActiveInstallation(installation))
        case .unreadable:
            self = .inactive(active: nil)
        }
    }
}

private extension TrUAPIActiveInstallation {
    init(_ installation: ActiveInstallation) {
        self.init(
            installationId: installation.installationId,
            deviceModel: installation.deviceModel,
            operatingSystem: installation.operatingSystem,
            activatedAt: installation.activatedAt
        )
    }
}
