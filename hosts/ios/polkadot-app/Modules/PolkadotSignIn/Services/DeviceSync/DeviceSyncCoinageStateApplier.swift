import Coinage
import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency

protocol DeviceSyncCoinageStateApplying {
    func applyHandedOffCoins(_ coins: [Chat.DeviceSyncHandedOffCoin]) async throws

    /// Returns the updates whose message isn't stored yet; a caller that keeps them applies them again later.
    @discardableResult
    func applyTransferStates(
        _ updates: [Chat.DeviceSyncCoinageMessageStatusUpdate]
    ) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate]
}

/// Writes coinage state received from a sibling. A handed-off coin is rebuilt from its derivation and stored as
/// committed, so it is never spent here, and a later recovery scan keeps that mark for the row it already has.
/// Nothing here marks coins or claims modified, which would send them back to their sender.
final class DeviceSyncCoinageStateApplier {
    private let databaseService: CoreDataServiceProtocol
    private let coinKeyDeriver: CoinKeyDeriving
    private let transferStateStore: TransferStateStoring
    private let logger: LoggerProtocol

    init(
        databaseService: CoreDataServiceProtocol,
        coinKeyDeriver: CoinKeyDeriving,
        transferStateStore: TransferStateStoring,
        logger: LoggerProtocol
    ) {
        self.databaseService = databaseService
        self.coinKeyDeriver = coinKeyDeriver
        self.transferStateStore = transferStateStore
        self.logger = logger
    }
}

extension DeviceSyncCoinageStateApplier: DeviceSyncCoinageStateApplying {
    func applyHandedOffCoins(_ coins: [Chat.DeviceSyncHandedOffCoin]) async throws {
        let rebuilt = try coins.map { try rebuild($0) }

        try await databaseService.performWrite { context in
            let mapper = CoinMapper()

            for coin in rebuilt {
                if let existing: CDCoin = try context.first(
                    for: NSPredicate(format: "%K == %@", #keyPath(CDCoin.identifier), coin.identifier)
                ) {
                    if existing.handoffMark == CoinHandoffMark.none.rawValue {
                        existing.handoffMark = CoinHandoffMark.committed.rawValue
                    }
                } else {
                    try mapper.populate(entity: context.insertNew(CDCoin.self), from: coin, using: context)
                }
            }
        }
    }

    @discardableResult
    func applyTransferStates(
        _ updates: [Chat.DeviceSyncCoinageMessageStatusUpdate]
    ) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        var waiting: [Chat.DeviceSyncCoinageMessageStatusUpdate] = []

        for update in updates {
            do {
                try await apply(update)
            } catch TransferStateStoreError.messageNotFound {
                waiting.append(update)
            }
        }

        if !waiting.isEmpty {
            logger.warning("\(waiting.count) synced transfer state(s) arrived before their message")
        }

        return waiting
    }
}

private extension DeviceSyncCoinageStateApplier {
    func apply(_ update: Chat.DeviceSyncCoinageMessageStatusUpdate) async throws {
        if try await isIncoming(update.messageId) {
            guard let state = update.incomingState else {
                if case .reclaimed = update.status {
                    logger.warning("Reclaim outcome for incoming message \(update.messageId) ignored")
                }
                return
            }
            try await transferStateStore.applySyncedIncoming(messageId: update.messageId, state: state)
        } else {
            guard let state = update.outgoingState else { return }
            try await transferStateStore.applySyncedOutgoing(messageId: update.messageId, state: state)
        }
    }

    func isIncoming(_ messageId: Chat.MessageId) async throws -> Bool {
        try await databaseService.performRead { context in
            let predicate = NSPredicate(format: "%K == %@", #keyPath(CDChatMessage.messageId), messageId)
            guard let message: CDChatMessage = try context.first(for: predicate) else {
                throw TransferStateStoreError.messageNotFound(messageId)
            }
            return Chat.LocalMessage.Status(rawValue: message.status)?.isIncoming ?? false
        }
    }

    /// Saved as never seen on chain: chain sync fills in age and presence while the coin is there, and a coin
    /// the recipient already claimed is never spendable here anyway.
    func rebuild(_ coin: Chat.DeviceSyncHandedOffCoin) throws -> Coin {
        let index = try CoinageKeyIndex(
            installation: CoinageInstallationId(value: coin.installationId),
            item: coin.derivationIndex
        )

        return try Coin(
            exponent: coin.exponent,
            derivationIndex: index,
            age: nil,
            isOnchain: false,
            handoffMark: .committed,
            publicKey: coinKeyDeriver.derivePublicKey(index: index)
        )
    }
}

/// Only settled rows travel, so a synced claim lands as finalized.
private extension Chat.DeviceSyncCoinageMessageStatusUpdate {
    var incomingState: IncomingTransferState? {
        switch status {
        case .none: nil
        case let .claimed(partial): IncomingTransferState(status: .claimedFinalized, actualValue: partial)
        case .failed: IncomingTransferState(status: .failed)
        case .reclaimed: nil
        }
    }

    var outgoingState: OutgoingTransferState? {
        switch status {
        case .none: nil
        case let .claimed(partial): OutgoingTransferState(status: .claimedFinalized, actualValue: partial)
        case .failed: OutgoingTransferState(status: .failed)
        case let .reclaimed(amount): OutgoingTransferState(status: .reclaimedFinalized, actualValue: amount)
        }
    }
}
