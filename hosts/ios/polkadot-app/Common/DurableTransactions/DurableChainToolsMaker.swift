import ChainRegistry
import DurableTransactions
import SubstrateSdk

struct DurableChainToolsMaker: ExtrinsicToolsMaking {
    let chainId: ChainId
    let chainRegistry: ChainRegistryProtocol
    let extrinsicFacade: ExtrinsicSubmissionMonitorFacade

    func makeTools(for version: Extrinsic.Version) throws -> DurableChainToolsProvider.Tools {
        guard let chain = chainRegistry.getChain(for: chainId) else {
            throw DurableTxError.chainViewUnavailable
        }

        // Durability must observe the finalized outcome, not just inclusion, so the watch follows each
        // extrinsic until its block is finalized.
        return try DurableChainToolsProvider.Tools(
            operationFactory: extrinsicFacade.createOperationFactory(chain: chain, extrinsicVersion: version),
            submitter: extrinsicFacade.makeForkProtectedSubmitter(
                chain: chain,
                trackingTill: .finalized,
                extrinsicVersion: version
            )
        )
    }
}
