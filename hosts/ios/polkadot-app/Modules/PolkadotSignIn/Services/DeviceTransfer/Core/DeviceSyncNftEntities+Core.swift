import Foundation
import TrUAPIHost

extension DeviceTransferNftBatch {
    /// Purses come first, because the core can store a cheque only after its purse.
    var syncEntities: [Chat.DeviceSyncEntity] {
        [
            .nftPurses(ledger.purses.map { Chat.DeviceSyncNftPurse($0) }),
            .nftHandoffs(ledger.handoffs.map { Chat.DeviceSyncNftHandoff($0) }),
            .nftCheques(cheques.map { Chat.DeviceSyncNftCheque($0) })
        ].filter { $0.itemCount > 0 }
    }

    init(
        purses: [TransferredPurse] = [],
        handoffs: [TransferredHandoff] = [],
        cheques: [TransferredCheque] = []
    ) {
        self.init(ledger: TransferredLedger(purses: purses, handoffs: handoffs), cheques: cheques)
    }
}

extension Chat.DeviceSyncNftPurse {
    init(_ purse: TransferredPurse) {
        id = purse.record.id
        name = purse.record.name
        ownerTag = purse.record.tag
        highestIndices = purse.highestIndices.map {
            Chat.DeviceSyncNftHighestItemIndex(installationId: $0.installation, index: $0.index)
        }
    }

    var corePurse: TransferredPurse {
        TransferredPurse(
            record: PurseRecord(id: id, name: name, tag: ownerTag),
            highestIndices: highestIndices.map { HighestItemIndex(installation: $0.installationId, index: $0.index) }
        )
    }
}

extension Chat.DeviceSyncNftHandoff {
    init(_ handoff: TransferredHandoff) {
        purseId = handoff.slot.purse
        installationId = handoff.slot.installation
        itemIndex = handoff.slot.index
        handoffTag = handoff.tag
        revision = handoff.revision.map {
            Chat.DeviceSyncNftRevision(instance: $0.instance, stateNonce: $0.stateNonce)
        }
    }

    var coreHandoff: TransferredHandoff {
        TransferredHandoff(
            slot: ItemSlot(purse: purseId, installation: installationId, index: itemIndex),
            tag: handoffTag,
            revision: revision.map { InstanceRevision(instance: $0.instance, stateNonce: $0.stateNonce) }
        )
    }
}

extension Chat.DeviceSyncNftCheque {
    init(_ transferred: TransferredCheque) {
        creator = transferred.creator.rawValue
        purseId = transferred.from
        createdAt = transferred.createdAt
        destination = transferred.destination
        cheque = transferred.cheque
    }

    func makeCoreCheque() throws -> TransferredCheque {
        try TransferredCheque(
            creator: ProductId(creator),
            from: purseId,
            createdAt: createdAt,
            destination: destination,
            cheque: cheque
        )
    }
}
