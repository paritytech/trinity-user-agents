import DurableTransactions
import Foundation

extension NSPredicate {
    /// The status set follows `DurableTxStatus.isLive`, so a status the engine adds later stays counted.
    static func liveTransactions(domain: TxDomainId) -> NSPredicate {
        let liveStatuses = DurableTxStatus.allCases.filter(\.isLive).map(\.rawValue)
        return NSPredicate(
            format: "%K == %@ AND %K IN %@",
            #keyPath(CDDurableTx.domainId),
            domain.rawValue,
            #keyPath(CDDurableTx.status),
            liveStatuses
        )
    }
}
