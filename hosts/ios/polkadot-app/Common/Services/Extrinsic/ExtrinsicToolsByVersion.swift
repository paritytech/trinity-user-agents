import Foundation
import ChainStore
import Operation_iOS
import os
import StructuredConcurrency
import SubstrateSdk
import TrUAPIHost

/// A chain's extrinsic tools for the version its runtime currently takes transactions in. The version is
/// resolved on every use, so after a runtime upgrade the next use gets tools built for the new version.
/// Tools are built once per version.
final class ExtrinsicToolsByVersion<Tools>: @unchecked Sendable {
    private let chainId: ChainId
    private let transaction: HostTransaction
    private let versionProvider: ExtrinsicVersionProviding
    private let makeTools: (Extrinsic.Version) throws -> Tools
    private let built = OSAllocatedUnfairLock<[Extrinsic.Version: Tools]>(initialState: [:])

    init(
        chainId: ChainId,
        transaction: HostTransaction,
        versionProvider: ExtrinsicVersionProviding,
        makeTools: @escaping (Extrinsic.Version) throws -> Tools
    ) {
        self.chainId = chainId
        self.transaction = transaction
        self.versionProvider = versionProvider
        self.makeTools = makeTools
    }

    func current() async throws -> Tools {
        let version = try await versionProvider.getExtrinsicVersion(for: chainId, building: transaction)

        if let cached = built.withLock({ $0[version] }) {
            return cached
        }

        let tools = try makeTools(version)

        return built.withLock { current in
            if let existing = current[version] { return existing }
            current[version] = tools
            return tools
        }
    }

    /// A wrapper that resolves the version when it runs, then runs what `makeWrapper` makes from that
    /// version's tools.
    func resolvingWrapper<Result>(
        operationQueue: OperationQueue,
        _ makeWrapper: @escaping (Tools) throws -> CompoundOperationWrapper<Result>
    ) -> CompoundOperationWrapper<Result> {
        let toolsOperation = AsyncTaskOperation { [self] in try await current() }

        let resultWrapper = OperationCombiningService<Result>.compoundNonOptionalWrapper(
            operationManager: OperationManager(operationQueue: operationQueue)
        ) {
            try makeWrapper(toolsOperation.extractNoCancellableResultData())
        }

        resultWrapper.addDependency(operations: [toolsOperation])

        return resultWrapper.insertingHead(operations: [toolsOperation])
    }
}
