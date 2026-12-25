import Foundation
import SubstrateSdk
import Operation_iOS

public extension RuntimeSyncService {
    func performSync(for chainId: ChainModel.Id, newVersion: RuntimeVersion) {
        guard let connection = knownChains[chainId] else {
            return
        }

        let metadataSyncWrapper = createMetadataSyncOperation(
            for: chainId,
            runtimeVersion: newVersion,
            connection: connection,
            runtimeFetchFactory: runtimeFetchFactory,
            runtimeLocalMigrator: runtimeLocalMigrator
        )

        let dependencies = metadataSyncWrapper.allOperations

        let processingOperation = ClosureOperation<SyncResult> {
            SyncResult(
                chainId: chainId,
                metadataSyncResult: metadataSyncWrapper.targetOperation.result,
                runtimeVersion: newVersion
            )
        }

        dependencies.forEach { processingOperation.addDependency($0) }

        processingOperation.completionBlock = { [weak self] in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    let result = try processingOperation.extractNoCancellableResultData()
                    self?.processSyncResult(result)
                } catch let error as BaseOperationError where error == .parentOperationCancelled {
                    return
                } catch {
                    let result = SyncResult(
                        chainId: chainId,
                        metadataSyncResult: .failure(error),
                        runtimeVersion: newVersion
                    )

                    self?.logger?.error("Error: \(error)")

                    self?.processSyncResult(result)
                }
            }
        }

        let wrapper = CompoundOperationWrapper(targetOperation: processingOperation, dependencies: dependencies)

        syncingChains[chainId] = wrapper

        operationQueue.addOperations(wrapper.allOperations, waitUntilFinished: false)
    }

    private func processSyncResult(_ result: SyncResult) {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        syncingChains[result.chainId] = nil

        addRetryRequestIfNeeded(for: result)

        notifyCompletion(for: result)
    }

    private func addRetryRequestIfNeeded(for result: SyncResult) {
        if case .failure = result.metadataSyncResult {
            let nextAttempt = retryAttempts[result.chainId].map { $0.attempt + 1 } ?? 1

            let retryAttempt = RetryAttempt(
                chainId: result.chainId,
                runtimeVersion: result.runtimeVersion,
                attempt: nextAttempt
            )

            retryAttempts[result.chainId] = retryAttempt

            rescheduleRetryIfNeeded()
        } else {
            retryAttempts[result.chainId] = nil
        }
    }

    private func rescheduleRetryIfNeeded() {
        guard retryScheduler == nil else {
            return
        }

        guard let maxAttempt = retryAttempts.max(by: { $0.value.attempt < $1.value.attempt })?
            .value.attempt else {
            return
        }

        if let delay = retryStrategy.reconnectAfter(attempt: maxAttempt) {
            retryScheduler = Scheduler(with: self)
            retryScheduler?.notifyAfter(delay)
        }
    }

    private func notifyCompletion(for result: SyncResult) {
        logger?.debug("Did complete sync \(result)")

        if case .success = result.metadataSyncResult {
            logger?.debug("Did sync metadata: \(result.chainId)")

            let event = RuntimeMetadataSyncCompleted(chainId: result.chainId, version: result.runtimeVersion)
            eventCenter.notify(with: event)
        }
    }

    private func createMetadataSyncOperation(
        for chainId: ChainModel.Id,
        runtimeVersion: RuntimeVersion,
        connection: JSONRPCEngine,
        runtimeFetchFactory: RuntimeFetchOperationFactoryProtocol,
        runtimeLocalMigrator: RuntimeLocalMigrating
    ) -> CompoundOperationWrapper<Void> {
        let localMetadataOperation = repository.fetchOperation(by: chainId, options: RepositoryFetchOptions())

        let remoteFetchWrapper: CompoundOperationWrapper<RawRuntimeMetadata>
        remoteFetchWrapper = OperationCombiningService.compoundNonOptionalWrapper(
            operationManager: OperationManager(operationQueue: operationQueue)
        ) {
            let currentItem = try localMetadataOperation
                .extractResultData(throwing: BaseOperationError.parentOperationCancelled)

            if
                let item = currentItem,
                item.version == runtimeVersion.specVersion,
                item.txVersion == runtimeVersion.transactionVersion,
                !runtimeLocalMigrator.needsMigration(for: item) {
                throw RuntimeSyncServiceError.skipMetadataUnchanged
            }

            return runtimeFetchFactory.createMetadataFetchWrapper(
                for: chainId,
                connection: connection
            )
        }

        remoteFetchWrapper.addDependency(operations: [localMetadataOperation])

        let saveMetadataOperation = repository.saveOperation({
            let rawMetadata = try remoteFetchWrapper.targetOperation.extractNoCancellableResultData()
            let metadataItem = RuntimeMetadataItem(
                chain: chainId,
                version: runtimeVersion.specVersion,
                txVersion: runtimeVersion.transactionVersion,
                localMigratorVersion: runtimeLocalMigrator.version,
                opaque: rawMetadata.isOpaque,
                metadata: rawMetadata.content
            )

            return [metadataItem]
        }, { [] })

        saveMetadataOperation.addDependency(remoteFetchWrapper.targetOperation)

        let filterOperation = ClosureOperation<Void> {
            do {
                _ = try saveMetadataOperation.extractNoCancellableResultData()
            } catch let error as RuntimeSyncServiceError where error == .skipMetadataUnchanged {
                return
            }
        }

        filterOperation.addDependency(saveMetadataOperation)

        let dependencies = [localMetadataOperation] + remoteFetchWrapper.allOperations + [saveMetadataOperation]

        return CompoundOperationWrapper(targetOperation: filterOperation, dependencies: dependencies)
    }
}
