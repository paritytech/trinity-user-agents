import Foundation
import SubstrateSdk

public extension ResourcesPallet {
    // TODO: remove with the legacy consumer registration payload once every People runtime drops it
    static var usernameOwnerOf: StorageCodingPath {
        StorageCodingPath(moduleName: name, itemName: "UsernameOwnerOf")
    }

    static var statementStoreAllowances: StorageCodingPath {
        StorageCodingPath(moduleName: name, itemName: "StatementStoreAllowances")
    }

    static var notificationRegistrationByAlias: StorageCodingPath {
        StorageCodingPath(moduleName: name, itemName: "NotificationRegistrationByAlias")
    }

    static var spentLongTermStorageAliases: StorageCodingPath {
        StorageCodingPath(moduleName: name, itemName: "SpentLongTermStorageAliases")
    }
}
