import Foundation
import Operation_iOS
import Testing
@testable import polkadot_app

@Suite("Device sync checkpoints")
struct DeviceSyncCheckpointTests {
    private let facade = UserDataStorageTestFacade()

    /// The offer id of a first exchange is stored before the paired host acknowledges anything. An update
    /// time on that row would make the next exchange send the changes since then, in place of everything.
    @Test("a checkpoint stored with only an offer id has no update time")
    func offerIdAloneLeavesNoUpdateTime() async throws {
        let account = Data(repeating: 7, count: 32)
        let offer = Chat.LastSyncOfferIdUpdate(statementAccountId: account, lastSyncOfferId: "offer")
        try await facade.makeRepo(mapper: LastSyncOfferIdMapper()).saveOperation({ [offer] }, { [] }).asyncExecute()

        let checkpoints = try await facade.makeRepo(mapper: DeviceSyncCheckpointMapper())
            .fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()

        #expect(checkpoints == [
            Chat.DeviceSyncCheckpoint(statementAccountId: account, outgoingUpdateTime: nil, lastSyncOfferId: "offer")
        ])
    }
}
