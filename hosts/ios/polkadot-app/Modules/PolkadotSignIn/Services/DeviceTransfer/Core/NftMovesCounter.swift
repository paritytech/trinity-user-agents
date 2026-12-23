import Foundation
import TrUAPIHost

protocol NftMovesCounting: Sendable {
    /// Moves that aren't final yet. A transfer doesn't carry them.
    func countMovesInFlight() async throws -> Int
}

struct CoreNftMovesCounter: NftMovesCounting {
    var runtimeProvider: @Sendable () -> TrUAPIHostRuntimeProviding? = { RootDependencyLocator.getDependency() }

    func countMovesInFlight() async throws -> Int {
        guard let provider = runtimeProvider() else {
            throw DeviceTransferCoreError.runtimeProviderMissing
        }
        return try await Int(provider.sharedRuntime().nftMovesInFlight())
    }
}
