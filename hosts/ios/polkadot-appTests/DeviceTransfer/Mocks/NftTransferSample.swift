@testable import polkadot_app
import Foundation
import TrUAPIHost

/// One purse, handoff and cheque, with a different value in each field.
enum NftTransferSample {
    static let batch = CoreDeviceTransferBatch.nft(DeviceTransferNftBatch(
        purses: [purse],
        handoffs: [handoff],
        cheques: [makeCheque(size: 2)]
    ))

    /// What the new phone's core stores, one call per entity.
    static let receivedBatches: [CoreDeviceTransferBatch] = [
        .nft(DeviceTransferNftBatch(purses: [purse])),
        .nft(DeviceTransferNftBatch(handoffs: [handoff])),
        .nft(DeviceTransferNftBatch(cheques: [makeCheque(size: 2)]))
    ]

    static func makeCheque(size: Int) -> TransferredCheque {
        TransferredCheque(
            creator: try! ProductId("shop.dot"),
            from: 3,
            createdAt: 1_700_000_000_000,
            destination: Data([0x01]),
            cheque: Data(repeating: 0x02, count: size)
        )
    }

    private static let purse = TransferredPurse(
        record: PurseRecord(id: 3, name: "Tickets", tag: Data([0x04, 0x05])),
        highestIndices: [HighestItemIndex(installation: Data(repeating: 0x06, count: 32), index: 7)]
    )

    private static let handoff = TransferredHandoff(
        slot: ItemSlot(purse: 3, installation: Data(repeating: 0x06, count: 32), index: 8),
        tag: Data([0x09]),
        revision: InstanceRevision(instance: 10, stateNonce: 11)
    )
}
