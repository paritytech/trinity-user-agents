@testable import polkadot_app
import Foundation
import Operation_iOS

final class MockDeviceSyncCheckpointRepositoryFactory: DeviceSyncCheckpointRepositoryMaking {
    private let repository = InMemoryDataProviderRepository<Chat.DeviceSyncCheckpoint>()

    func createRepository(forFilter _: NSPredicate?) -> AnyDataProviderRepository<Chat.DeviceSyncCheckpoint> {
        AnyDataProviderRepository(repository)
    }

    func save(_ checkpoints: [Chat.DeviceSyncCheckpoint]) async throws {
        try await repository.saveOperation({ checkpoints }, { [] }).asyncExecute()
    }

    func fetchAll() async throws -> [Chat.DeviceSyncCheckpoint] {
        try await repository.fetchAllOperation(with: .init()).asyncExecute()
    }
}
