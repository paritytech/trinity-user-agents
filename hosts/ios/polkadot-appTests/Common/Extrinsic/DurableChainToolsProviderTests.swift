import Foundation
import Testing
@testable import polkadot_app

@Suite("DurableChainToolsProvider")
struct DurableChainToolsProviderTests {
    @Test("a chain no durable transaction lives on fails instead of getting tools for an unsigned transaction")
    func unexpectedChainFails() async {
        let registry = MockChainRegistry()
        let provider = DurableChainToolsProvider(
            chainRegistry: registry,
            extrinsicFacade: ExtrinsicSubmissionMonitorFacade(
                chainRegistry: registry,
                substrateStorageFacade: SubstrateStorageTestFacade(),
                operationQueue: OperationQueue()
            ),
            requiredExtensions: [AppConfig.Chains.peopleChain: RequiredTransactionExtensions.peopleDurable]
        )

        await #expect(throws: DurableChainToolsError.self) {
            try await provider.extrinsicSubmitter(for: AppConfig.Chains.assethubChain)
        }
    }
}
