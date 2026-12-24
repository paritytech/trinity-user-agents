import Foundation
import TrUAPIHost

struct DeviceTransferNftApplier {
    let core: DeviceTransferCore
    let logger: LoggerProtocol

    func applyPurses(_ purses: [Chat.DeviceSyncNftPurse]) async throws {
        try await core.apply(.nft(DeviceTransferNftBatch(purses: purses.map(\.corePurse))))
    }

    func applyHandoffs(_ handoffs: [Chat.DeviceSyncNftHandoff]) async throws {
        try await core.apply(.nft(DeviceTransferNftBatch(handoffs: handoffs.map(\.coreHandoff))))
    }

    func applyCheques(_ cheques: [Chat.DeviceSyncNftCheque]) async throws {
        let coreCheques = cheques.compactMap(makeCoreChequeOrSkip)
        try await core.apply(.nft(DeviceTransferNftBatch(cheques: coreCheques)))
    }
}

private extension DeviceTransferNftApplier {
    func makeCoreChequeOrSkip(_ cheque: Chat.DeviceSyncNftCheque) -> TransferredCheque? {
        do {
            return try cheque.makeCoreCheque()
        } catch {
            logger.warning("Skipping an NFT cheque with an invalid creator \(cheque.creator): \(error)")
            return nil
        }
    }
}
