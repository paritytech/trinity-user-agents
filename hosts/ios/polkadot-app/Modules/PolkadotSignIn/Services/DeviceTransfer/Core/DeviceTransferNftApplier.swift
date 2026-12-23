import Foundation
import TrUAPIHost

enum DeviceTransferNftError: Error {
    case notNftEntity(String)
}

/// Stores received NFT data in the new phone's core.
struct DeviceTransferNftApplier {
    let core: DeviceTransferCore
    let logger: LoggerProtocol

    func apply(_ entity: Chat.DeviceSyncEntity) async throws {
        try await core.apply(.nft(makeBatch(from: entity)))
    }
}

private extension DeviceTransferNftApplier {
    func makeBatch(from entity: Chat.DeviceSyncEntity) throws -> DeviceTransferNftBatch {
        switch entity {
        case let .nftPurses(purses):
            DeviceTransferNftBatch(purses: purses.map(\.corePurse))
        case let .nftHandoffs(handoffs):
            DeviceTransferNftBatch(handoffs: handoffs.map(\.coreHandoff))
        case let .nftCheques(cheques):
            DeviceTransferNftBatch(cheques: cheques.compactMap(makeChequeOrSkip))
        default:
            throw DeviceTransferNftError.notNftEntity(entity.logLabel)
        }
    }

    func makeChequeOrSkip(_ cheque: Chat.DeviceSyncNftCheque) -> TransferredCheque? {
        do {
            return try cheque.makeCoreCheque()
        } catch {
            logger.warning("Skipping an NFT cheque with an invalid creator \(cheque.creator): \(error)")
            return nil
        }
    }
}
