@testable import polkadot_app
import Foundation
import SubstrateSdk
import SubstrateSdkExt
import Testing
import TrUAPIHost

struct DeviceTransferNftTests {
    private static let installationId = Data(repeating: 0x22, count: 32)
    private static let installationHex = String(repeating: "22", count: 32)

    /// The same vectors as `SyncScaleConformanceTest` in the Android app: the two phones may differ in platform.
    @Test("NFT entities keep the layout shared with Android", arguments: Self.vectors)
    func entitiesMatchAndroidVectors(_ vector: Vector) throws {
        #expect(try vector.entity.scaleEncoded().toHex() == vector.hex)
        #expect(try Chat.DeviceSyncEntity.fromScaleEncoded(vector.hex.fromHex()) == vector.entity)
    }

    @Test("A cheque larger than one message is left out, because sending it would close the data channel")
    func oversizedChequeIsLeftOut() async {
        let small = NftTransferSample.makeCheque(size: 2)
        let oversized = NftTransferSample.makeCheque(size: DeviceSyncEntityChunker.defaultMaxPayloadSize)
        let core = RecordingTransferCore(exported: .success(.nft(DeviceTransferNftBatch(cheques: [oversized, small]))))

        let entities = await DeviceTransferNftCollector(core: core, logger: MockLogger()).collectEntities()

        #expect(entities == [.nftCheques([Chat.DeviceSyncNftCheque(small)])])
    }

    @Test("A cheque of an unknown kind of creator is skipped, and the cheques around it are stored")
    func invalidCreatorSkipsOneCheque() async throws {
        let valid = NftTransferSample.makeCheque(size: 2)
        let invalid = Chat.DeviceSyncNftCheque(
            creator: "",
            purseId: 3,
            createdAt: 1,
            destination: Data(),
            cheque: Data()
        )
        let core = RecordingTransferCore()

        try await DeviceTransferNftApplier(core: core, logger: MockLogger())
            .apply(.nftCheques([invalid, Chat.DeviceSyncNftCheque(valid)]))

        #expect(core.appliedBatches == [.nft(DeviceTransferNftBatch(cheques: [valid]))])
    }
}

extension DeviceTransferNftTests {
    struct Vector: Sendable, CustomTestStringConvertible {
        let entity: Chat.DeviceSyncEntity
        let hex: String

        var testDescription: String { entity.logLabel }
    }

    static let vectors = [purses, handoffs, cheques]

    private static let purses = Vector(
        entity: .nftPurses([
            Chat.DeviceSyncNftPurse(
                id: 3,
                name: "Tickets",
                ownerTag: Data([0x01, 0x02]),
                highestIndices: [Chat.DeviceSyncNftHighestItemIndex(installationId: installationId, index: 7)]
            ),
            Chat.DeviceSyncNftPurse(id: .max, name: "Main", ownerTag: Data(), highestIndices: [])
        ]),
        hex: [
            "0d08",
            "03000000", "1c5469636b657473", "080102", "04", installationHex, "07000000",
            "ffffffff", "104d61696e", "00", "00"
        ].joined()
    )

    private static let handoffs = Vector(
        entity: .nftHandoffs([
            makeHandoff(revision: Chat.DeviceSyncNftRevision(instance: 5, stateNonce: 6)),
            makeHandoff(revision: nil)
        ]),
        hex: [
            "0e08",
            "03000000", installationHex, "07000000", "04aa", "01", "0500000000000000", "0600000000000000",
            "03000000", installationHex, "07000000", "04aa", "00"
        ].joined()
    )

    private static let cheques = Vector(
        entity: .nftCheques([Chat.DeviceSyncNftCheque(
            creator: "a.dot",
            purseId: 3,
            createdAt: 1_700_000_000_000,
            destination: Data([0x01]),
            cheque: Data([0x02, 0x03])
        )]),
        hex: ["0f04", "14612e646f74", "03000000", "0068e5cf8b010000", "0401", "080203"].joined()
    )

    private static func makeHandoff(revision: Chat.DeviceSyncNftRevision?) -> Chat.DeviceSyncNftHandoff {
        Chat.DeviceSyncNftHandoff(
            purseId: 3,
            installationId: installationId,
            itemIndex: 7,
            handoffTag: Data([0xAA]),
            revision: revision
        )
    }
}
