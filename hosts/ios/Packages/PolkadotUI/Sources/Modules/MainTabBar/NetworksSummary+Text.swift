import Foundation

public extension NetworkCondition {
    var title: String {
        switch self {
        case .fine:
            String(localized: .Common.networkConditionConnected)
        case .slow:
            String(localized: .Common.networkConditionSlow)
        case .connecting:
            String(localized: .Common.networkConditionConnecting)
        case .offline:
            String(localized: .Common.networkConditionOffline)
        }
    }
}

public extension NetworksSummary.Network {
    var title: String {
        switch icon {
        case .people:
            "People"
        case .assetHub:
            "Hub"
        case .bulletin:
            "Bulletin"
        case .statementStore:
            "Store"
        }
    }

    /// What the user can expect while the network is slow or offline.
    var note: String? {
        switch condition {
        case .slow:
            slowNote
        case .offline:
            offlineNote
        case .fine,
             .connecting:
            nil
        }
    }
}

private extension NetworksSummary.Network {
    var slowNote: String? {
        switch icon {
        case .people:
            String(localized: .Common.networkPeopleSlowNote)
        case .assetHub:
            String(localized: .Common.networkHubSlowNote)
        case .bulletin:
            String(localized: .Common.networkBulletinSlowNote)
        case .statementStore:
            nil
        }
    }

    var offlineNote: String {
        switch icon {
        case .people:
            String(localized: .Common.networkPeopleOfflineNote)
        case .assetHub:
            String(localized: .Common.networkHubOfflineNote)
        case .bulletin:
            String(localized: .Common.networkBulletinOfflineNote)
        case .statementStore:
            String(localized: .Common.networkStoreOfflineNote)
        }
    }
}
