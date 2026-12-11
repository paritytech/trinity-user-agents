import Foundation
import SubstrateSdk
import SubstrateSdkExt
import ChainRegistry
import StructuredConcurrency
import TrUAPIHost

/// Reads People's storage over the app's connection to the chain username claims go to.
final class AppDubCheckHostBridge: DubCheckHostBridge, @unchecked Sendable {
    private let chainId: ChainModel.Id
    private let chainRegistry: ChainRegistryProtocol

    init(chainId: ChainModel.Id, chainRegistry: ChainRegistryProtocol) {
        self.chainId = chainId
        self.chainRegistry = chainRegistry
    }

    func peopleStorage(key: Data) async throws -> Data? {
        let connection = try chainRegistry.getConnectionOrError(for: chainId)
        let value: String? = try await connection.asyncCallMethod(
            RPCMethod.getStorage,
            params: [key.toHex(includePrefix: true)],
            options: JSONRPCOptions()
        )
        return try value?.fromHex()
    }
}
