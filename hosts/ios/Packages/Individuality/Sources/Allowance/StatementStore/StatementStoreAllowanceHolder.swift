import Foundation
import SubstrateSdk

public enum StatementStoreAllowanceHolder: Equatable, Sendable {
    case local(accountId: AccountId, signerKeyId: String)
    case remote(accountId: AccountId)

    public var accountId: AccountId {
        switch self {
        case let .local(accountId, _),
             let .remote(accountId):
            accountId
        }
    }

    public var signerKeyId: String? {
        switch self {
        case let .local(_, signerKeyId):
            signerKeyId
        case .remote:
            nil
        }
    }
}
