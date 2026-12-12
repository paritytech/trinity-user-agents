import BackgroundExecution
import ChainRegistry
import ChainStore
import DurableTransactions
import ExtrinsicService
import Foundation
import os
import SubstrateSdk
import SubstrateSdkExt
import TrUAPIHost

/// The app's chain-bound extrinsic tools for the durability engine, resolved from the chain registry.
///
/// Each request takes the tools for the version the chain's runtime takes durable transactions in (see
/// ``ExtrinsicToolsByVersion``), so a runtime upgrade while the app runs switches to freshly built tools instead
/// of reusing a version the chain no longer takes (a signed V5 on a pipeline without
/// `VerifyMultiSignature` would go out unsigned). The fee estimator resolves its version the same way, so
/// the estimate and the submission agree. The engine's requests do not say what they carry, so
/// `transactions` names the kind that covers every durable transaction on each chain, and the version is
/// the one for that kind. A chain `transactions` does not name has no durable transactions.
final class DurableChainToolsProvider: DurableChainToolsProviding, @unchecked Sendable {
    struct Tools {
        let operationFactory: any ExtrinsicOperationFactoryProtocol
        let submitter: any ExtrinsicSubmitting
    }

    private let chainRegistry: ChainRegistryProtocol
    private let extrinsicFacade: ExtrinsicSubmissionMonitorFacade
    private let transactions: [ChainId: HostTransaction]
    private let toolsByChain = OSAllocatedUnfairLock<[ChainId: ExtrinsicToolsByVersion<Tools>]>(initialState: [:])

    init(
        chainRegistry: ChainRegistryProtocol,
        extrinsicFacade: ExtrinsicSubmissionMonitorFacade,
        transactions: [ChainId: HostTransaction]
    ) {
        self.chainRegistry = chainRegistry
        self.extrinsicFacade = extrinsicFacade
        self.transactions = transactions
    }

    func extrinsicOperationFactory(for chainId: ChainId) async throws -> any ExtrinsicOperationFactoryProtocol {
        try await toolsByVersion(for: chainId).current().operationFactory
    }

    func extrinsicSubmitter(for chainId: ChainId) async throws -> any ExtrinsicSubmitting {
        try await toolsByVersion(for: chainId).current().submitter
    }
}

enum DurableChainToolsError: Error {
    /// No durable transaction lives on the chain, so no kind of transaction is named for it.
    case unexpectedChain(ChainId)
}

private extension DurableChainToolsProvider {
    func toolsByVersion(for chainId: ChainId) throws -> ExtrinsicToolsByVersion<Tools> {
        guard let transaction = transactions[chainId] else {
            throw DurableChainToolsError.unexpectedChain(chainId)
        }

        return toolsByChain.withLock { current in
            if let existing = current[chainId] { return existing }

            let made = ExtrinsicToolsByVersion<Tools>(
                chainId: chainId,
                transaction: transaction,
                versionProvider: extrinsicFacade.versionProvider
            ) { [chainRegistry, extrinsicFacade] extrinsicVersion in
                guard let chain = chainRegistry.getChain(for: chainId) else {
                    throw DurableTxError.chainViewUnavailable
                }

                // Durability must observe the finalized outcome, not just inclusion, so the watch follows each
                // extrinsic until its block is finalized.
                return try Tools(
                    operationFactory: extrinsicFacade.createOperationFactory(
                        chain: chain,
                        extrinsicVersion: extrinsicVersion
                    ),
                    submitter: extrinsicFacade.makeForkProtectedSubmitter(
                        chain: chain,
                        trackingTill: .finalized,
                        extrinsicVersion: extrinsicVersion
                    )
                )
            }
            current[chainId] = made
            return made
        }
    }
}
