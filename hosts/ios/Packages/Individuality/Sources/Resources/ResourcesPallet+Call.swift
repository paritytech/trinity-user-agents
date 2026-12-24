import Foundation
import SubstrateSdk
import SubstrateSdkExt

public extension ResourcesPallet {
    /// call_index: 12
    /// Origin: LongTermStorageClaim(alias, collection) via AsResources(ClaimLongTermStorage(..))
    /// counter: 0..LongTermStorageClaimsPerPeriod-1; each counter produces distinct alias
    struct ClaimLongTermStorageCall: RuntimeCallConvertible {
        public var moduleName: String { ResourcesPallet.name }
        public var name: String { "claim_long_term_storage" }

        enum CodingKeys: String, CodingKey {
            case period
            case counter
            case accountId = "account_id"
        }

        @StringCodable public var period: UInt32
        @StringCodable public var counter: UInt8
        @BytesCodable public var accountId: Data

        public init(period: UInt32, counter: UInt8, accountId: Data) {
            self.period = period
            self.counter = counter
            _accountId = BytesCodable(wrappedValue: accountId)
        }
    }

    /// call_index: 10
    /// Origin: StmtStoreAlias via AsResources(RegisterStatementStoreAllowance(..))
    struct SetStatementStoreAccountCall: RuntimeCallConvertible {
        public var moduleName: String { ResourcesPallet.name }
        public var name: String { "set_statement_store_account" }

        enum CodingKeys: String, CodingKey {
            case period
            case seq
            case targetAccount = "target_account"
        }

        @StringCodable public var period: UInt32
        @StringCodable public var seq: UInt32
        @BytesCodable public var targetAccount: Data

        public init(period: UInt32, seq: UInt32, targetAccount: Data) {
            _period = StringCodable(wrappedValue: period)
            _seq = StringCodable(wrappedValue: seq)
            _targetAccount = BytesCodable(wrappedValue: targetAccount)
        }
    }

    struct ReplaceStatementStoreAccountCall: RuntimeCallConvertible {
        public static let callName = "replace_statement_store_account"

        public var moduleName: String { ResourcesPallet.name }
        public var name: String { Self.callName }

        enum CodingKeys: String, CodingKey {
            case period
            case alias
            case newAccount = "new_account"
            case since
        }

        @StringCodable public var period: UInt32
        @BytesCodable public var alias: Data
        @BytesCodable public var newAccount: Data
        @StringCodable public var since: UInt64

        public init(period: UInt32, alias: Data, newAccount: Data, since: UInt64) {
            _period = StringCodable(wrappedValue: period)
            _alias = BytesCodable(wrappedValue: alias)
            _newAccount = BytesCodable(wrappedValue: newAccount)
            _since = StringCodable(wrappedValue: since)
        }
    }

    /// Origin: NotificationAlias via AsResources(RegisterNotificationForCollection(..)).
    /// Binds `accountId` to one statement of the notification allowance until the period ends plus grace.
    struct SetNotificationStatementAccountForSequenceCall: RuntimeCallConvertible {
        public var moduleName: String { ResourcesPallet.name }
        public var name: String { "set_notification_statement_account_for_sequence" }

        enum CodingKeys: String, CodingKey {
            case reference
            case accountId = "account_id"
        }

        public let reference: NotificationReference
        @BytesCodable public var accountId: Data

        public init(reference: NotificationReference, accountId: Data) {
            self.reference = reference
            _accountId = BytesCodable(wrappedValue: accountId)
        }
    }

    struct NotificationReference: Codable, Equatable {
        @StringCodable public var period: UInt32
        @StringCodable public var seq: UInt8

        public init(period: UInt32, seq: UInt8) {
            _period = StringCodable(wrappedValue: period)
            _seq = StringCodable(wrappedValue: seq)
        }
    }
}
