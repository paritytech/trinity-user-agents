import Foundation
import TrUAPIHost

/// Reads the NFT data of the old phone's core.
struct DeviceTransferNftCollector {
    /// Without a core there is no NFT data to send.
    let core: DeviceTransferCore?
    var maxEntitySize = DeviceSyncEntityChunker.defaultMaxPayloadSize
    let logger: LoggerProtocol

    /// Returns nothing when the core can't export, because the chats and coins must still move.
    func collectEntities() async -> [Chat.DeviceSyncEntity] {
        guard let core else { return [] }

        do {
            switch try await core.export(.nft) {
            case var .nft(batch):
                batch.cheques = try sendableCheques(in: batch)
                return batch.syncEntities
            }
        } catch {
            logger.error("Device transfer continues without NFT data: \(error)")
            return []
        }
    }
}

private extension DeviceTransferNftCollector {
    /// The chunker can't split one cheque, and a message over the budget closes the data channel.
    func sendableCheques(in batch: DeviceTransferNftBatch) throws -> [TransferredCheque] {
        let sendable = try batch.cheques.filter { cheque in
            let entity = Chat.DeviceSyncEntity.nftCheques([Chat.DeviceSyncNftCheque(cheque)])
            return try entity.scaleEncoded().count <= maxEntitySize
        }

        let oversized = batch.cheques.count - sendable.count
        if oversized > 0 {
            logger.warning("Device transfer left out \(oversized) NFT cheque(s) larger than one message")
        }
        return sendable
    }
}
