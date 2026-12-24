import Foundation
import Keystore_iOS

enum SettingsKey: String {
    case username = "username.v3"
    case usernameClaimed = "usernameClaimed.v3"
    case waitingRoomNotificationDate
    case registrationStartNotificationDates
    case gameAboutToStartNotificationDate
    case registrationOpenNotificationDates
    case playerTooltipShown
    case swipeTooltipShown
    case selectedCurrencyCode
    case productGameReminders
    case deviceEncryptId = "deviceEncryptId.v3"
    case installationKeyId = "io.polkadot.app.entropy.id.v3"
    case nextSyncUpdateId = "nextSyncUpdateId.v3"
    case deviceTransferCheckpoint = "deviceTransferCheckpoint.v3"
    case deviceTransferCheckpointSender = "deviceTransferCheckpointSender.v3"
    case installationStatus = "installationStatus.v3"
    case themeSelected = "themeSelected.v3"
    case gameCalendarReminder
    case localNetworkPermissionRequested
    case backendSessionId = "backendSessionId.v3"
    case showTransferStrategyDebug
    case hostPlacementEnabled
    case coinageRecyclingStrategy
    case tabBarLabelsEnabled
    case tabBarAlwaysShownEnabled
    case debugPocketCards
    case issueReportGitHubUsername
    case stackChainCacheKeys
    case remoteConfigFlagOverrides
    case runningStack
    #if TESTNET_FEATURE
        case tipsResetPending
    #endif
}

extension SettingsKey {
    /// Whether every stack uses the same value: the seed and what belongs to the app or the device. Anything about a
    /// wallet's data on a network, or about products, is kept for each stack. ``StackSettingsManager`` reads it. The
    /// stores in the app group choose their own key.
    var isSharedByStacks: Bool {
        switch self {
        case .installationKeyId,
             .runningStack,
             .selectedCurrencyCode,
             .themeSelected,
             .tabBarLabelsEnabled,
             .tabBarAlwaysShownEnabled,
             .playerTooltipShown,
             .swipeTooltipShown,
             .localNetworkPermissionRequested,
             .showTransferStrategyDebug,
             .hostPlacementEnabled,
             .issueReportGitHubUsername,
             .remoteConfigFlagOverrides:
            true
        case .username,
             .usernameClaimed,
             .waitingRoomNotificationDate,
             .registrationStartNotificationDates,
             .gameAboutToStartNotificationDate,
             .registrationOpenNotificationDates,
             .productGameReminders,
             .gameCalendarReminder,
             .deviceEncryptId,
             .nextSyncUpdateId,
             .deviceTransferCheckpoint,
             .deviceTransferCheckpointSender,
             .installationStatus,
             .backendSessionId,
             .coinageRecyclingStrategy,
             .debugPocketCards,
             .stackChainCacheKeys:
            false
        #if TESTNET_FEATURE
            case .tipsResetPending:
                true
        #endif
        }
    }
}

extension SettingsManagerProtocol {
    func integerArray(for setting: SettingsKey) -> [Int]? {
        anyValue(for: setting.rawValue) as? [Int]
    }

    func removeValue(for setting: SettingsKey) {
        removeValue(for: setting.rawValue)
    }

    func integer(for setting: SettingsKey) -> Int? {
        integer(for: setting.rawValue)
    }

    func set(value: Int, for setting: SettingsKey) {
        set(value: value, for: setting.rawValue)
    }

    func set(intArray: [Int], for setting: SettingsKey) {
        set(anyValue: intArray, for: setting.rawValue)
    }

    func set(value: Bool, for setting: SettingsKey) {
        set(value: value, for: setting.rawValue)
    }

    func value(for setting: SettingsKey) -> Bool {
        bool(for: setting.rawValue) ?? false
    }

    func set(string value: String, for key: SettingsKey) {
        set(string: value, for: key.rawValue)
    }

    func string(for key: SettingsKey) -> String? {
        string(for: key.rawValue)
    }

    func set(string value: String, for key: String) {
        set(anyValue: value, for: key)
    }

    func string(for key: String) -> String? {
        anyValue(for: key) as? String
    }
}
