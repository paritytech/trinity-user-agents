import Coinage
import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import SubstrateSdkExt

protocol DeviceSyncCoinageStateCollecting {
    /// Handed-off coins, settled claims and settled outgoing transfers: everything on a full collection
    /// (`cutoff == nil`), otherwise what changed after `cutoff`. Collected after the messages the statuses refer to.
    func collect(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity]
    /// Rows `collect` reads; a row it can't map isn't sent, so this can be slightly higher.
    func count(after cutoff: Date?) async throws -> Int
}

struct DeviceSyncCoinageStateCollector {
    private let databaseService: CoreDataServiceProtocol

    init(databaseService: CoreDataServiceProtocol) {
        self.databaseService = databaseService
    }
}

extension DeviceSyncCoinageStateCollector: DeviceSyncCoinageStateCollecting {
    func collect(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        try await databaseService.performRead { context in
            let coins = try Self.collectHandedOffCoins(after: cutoff, in: context)
            let claims = try Self.collectSettledClaims(after: cutoff, in: context)
            let outgoing = try Self.collectSettledOutgoing(after: cutoff, in: context)

            let statuses = claims + outgoing

            return [
                coins.isEmpty ? nil : .coinsHandedOff(coins),
                statuses.isEmpty ? nil : .coinageMessagesStatusUpdated(statuses)
            ].compactMap { $0 }
        }
    }

    func count(after cutoff: Date?) async throws -> Int {
        try await databaseService.performRead { context in
            try context.count(for: Self.handedOffCoinsRequest(after: cutoff))
                + context.count(for: Self.settledClaimsRequest(after: cutoff))
                + context.count(for: Self.settledOutgoingRequest(after: cutoff))
        }
    }
}

private extension DeviceSyncCoinageStateCollector {
    static func collectHandedOffCoins(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncHandedOffCoin] {
        let mapper = CoinMapper()

        return try context.fetch(handedOffCoinsRequest(after: cutoff)).map { entity in
            let coin = try mapper.transform(entity: entity)
            return Chat.DeviceSyncHandedOffCoin(
                installationId: coin.derivationIndex.installation.value,
                derivationIndex: coin.derivationIndex.item,
                exponent: coin.exponent
            )
        }
    }

    static func collectSettledClaims(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        try context.fetch(settledClaimsRequest(after: cutoff)).compactMap { row in
            guard
                let message = row.message,
                let messageId = message.messageId,
                let peer = try? message.chat?.contact?.identifier?.fromHex()
            else {
                return nil
            }

            let state = try TransferStateRows.incoming(from: row)

            return Chat.DeviceSyncCoinageMessageStatusUpdate(
                chatId: .contact(accountId: peer),
                messageId: messageId,
                status: state.status == .claimedFinalized ? .claimed(partial: state.actualValue) : .failed
            )
        }
    }

    static func collectSettledOutgoing(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        try context.fetch(settledOutgoingRequest(after: cutoff)).compactMap { row in
            guard
                let message = row.message,
                let messageId = message.messageId,
                let peer = try? message.chat?.contact?.identifier?.fromHex()
            else {
                return nil
            }

            guard let status = try TransferStateRows.outgoing(from: row).syncStatus else {
                return nil
            }

            return Chat.DeviceSyncCoinageMessageStatusUpdate(
                chatId: .contact(accountId: peer),
                messageId: messageId,
                status: status
            )
        }
    }
}

private extension OutgoingTransferState {
    /// Only terminal rows are collected; a reclaimed row without its amount can't be described and stays local.
    var syncStatus: Chat.DeviceSyncCoinageMessageStatus? {
        switch status {
        case .claimedFinalized: .claimed(partial: actualValue)
        case .reclaimedFinalized: actualValue.map { .reclaimed(amount: $0) }
        case .failed: .failed
        case .sending,
             .sent,
             .claimed,
             .sentFinalized,
             .unclaimed,
             .reclaiming,
             .reclaimed,
             .reclaimFailed: nil
        }
    }
}

private extension DeviceSyncCoinageStateCollector {
    /// Only committed hand-offs: a pending mark is released at launch when its message never went out.
    static func handedOffCoinsRequest(after cutoff: Date?) -> NSFetchRequest<CDCoin> {
        let committed = NSPredicate(
            format: "%K == %d",
            #keyPath(CDCoin.handoffMark),
            Int(CoinHandoffMark.committed.rawValue)
        )
        let request = NSFetchRequest<CDCoin>(entityName: "CDCoin")
        request.predicate = cutoff.map {
            NSCompoundPredicate(andPredicateWithSubpredicates: [
                committed,
                NSPredicate(format: "%K >= %@", #keyPath(CDCoin.handoffCommittedAt), $0 as NSDate)
            ])
        } ?? committed
        return request
    }

    static func settledOutgoingRequest(after cutoff: Date?) -> NSFetchRequest<CDOutgoingTransferState> {
        let settled = NSPredicate(
            format: "%K IN %@",
            #keyPath(CDOutgoingTransferState.status),
            OutgoingTransferState.Status.terminalRawValues.map { NSNumber(value: $0) }
        )
        let request = NSFetchRequest<CDOutgoingTransferState>(entityName: "CDOutgoingTransferState")
        request.predicate = cutoff.map {
            NSCompoundPredicate(andPredicateWithSubpredicates: [
                settled,
                NSPredicate(format: "%K >= %@", #keyPath(CDOutgoingTransferState.modifiedAt), $0 as NSDate)
            ])
        } ?? settled
        return request
    }

    static func settledClaimsRequest(after cutoff: Date?) -> NSFetchRequest<CDIncomingTransferState> {
        let settled = NSPredicate(
            format: "%K IN %@",
            #keyPath(CDIncomingTransferState.status),
            IncomingTransferState.Status.terminalRawValues.map { NSNumber(value: $0) }
        )
        let request = NSFetchRequest<CDIncomingTransferState>(entityName: "CDIncomingTransferState")
        request.predicate = cutoff.map {
            NSCompoundPredicate(andPredicateWithSubpredicates: [
                settled,
                NSPredicate(format: "%K >= %@", #keyPath(CDIncomingTransferState.modifiedAt), $0 as NSDate)
            ])
        } ?? settled
        return request
    }
}
