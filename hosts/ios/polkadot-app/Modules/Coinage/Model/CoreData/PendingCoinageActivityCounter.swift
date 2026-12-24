import Coinage
import CoreData
import DurableTransactions
import Foundation
import Operation_iOS

/// Coinage work only this device can finish, so a device transfer warns before leaving it behind.
struct PendingCoinageActivity: Equatable, Sendable {
    /// Incoming transfers not settled yet. A claim this phone starts after the count mints into an
    /// installation the new phone's rescan may already have passed, so the ledger alone can't vouch for them.
    let receiving: Int
    /// Includes rows waiting to be built: their inputs are locked and only this phone will ever build them.
    let txOperations: Int

    var isEmpty: Bool { receiving == 0 && txOperations == 0 }
}

protocol PendingCoinageActivityCounting: Sendable {
    func countPendingActivity() async throws -> PendingCoinageActivity
}

final class PendingCoinageActivityCounter: PendingCoinageActivityCounting, @unchecked Sendable {
    private let databaseService: CoreDataServiceProtocol

    init(storageFacade: StorageFacadeProtocol) {
        databaseService = storageFacade.databaseService
    }

    func countPendingActivity() async throws -> PendingCoinageActivity {
        try await databaseService.performRead { context in
            try PendingCoinageActivity(
                receiving: context.count(for: Self.unsettledIncomingTransfers),
                txOperations: context.count(for: Self.liveCoinageTransactions)
            )
        }
    }
}

private extension PendingCoinageActivityCounter {
    static var unsettledIncomingTransfers: NSFetchRequest<CDChatMessage> {
        let request = NSFetchRequest<CDChatMessage>(entityName: String(describing: CDChatMessage.self))
        request.predicate = .incomingCoinageSendMessages()
        return request
    }

    static var liveCoinageTransactions: NSFetchRequest<CDDurableTx> {
        let request = NSFetchRequest<CDDurableTx>(entityName: String(describing: CDDurableTx.self))
        request.predicate = .liveTransactions(domain: .coinage)
        return request
    }
}
