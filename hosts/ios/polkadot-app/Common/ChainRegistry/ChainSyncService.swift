import Foundation
import Operation_iOS
import SubstrateSdk
import CommonService
import ChainRegistry
import EventCenter

final class ChainSyncService: BaseSyncService {
    struct SyncModel {
        let newOrUpdated: [ChainModel]
        let removed: [ChainModel]
    }

    // MARK: Properties

    private let chainsSource: StackChainsSourceProtocol
    private let chainConverter: ChainModelConversionProtocol
    private let repository: AnyDataProviderRepository<ChainModel>
    private let eventCenter: EventCenterProtocol
    private let operationQueue: OperationQueue
    private var resyncAfterCurrentSync = false

    // MARK: Initial methods

    init(
        chainsSource: StackChainsSourceProtocol,
        chainConverter: ChainModelConversionProtocol,
        repository: AnyDataProviderRepository<ChainModel>,
        eventCenter: EventCenterProtocol,
        operationQueue: OperationQueue,
        retryStrategy: ReconnectionStrategyProtocol = ExponentialReconnection(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.chainsSource = chainsSource
        self.chainConverter = chainConverter
        self.repository = repository
        self.eventCenter = eventCenter
        self.operationQueue = operationQueue

        super.init(retryStrategy: retryStrategy, logger: logger)

        eventCenter.add(observer: self, dispatchIn: nil)
    }

    override func performSyncUp() {
        logger.debug("[ChainSync] Did start chains sync")

        let localChainsOperation = repository.fetchAllOperation(with: .init())
        let remoteChainsWrapper = chainsSource.asyncWaitChains()

        let mappingOperation = createMappingOperation(
            localChainsOperation: localChainsOperation,
            remoteChainsWrapper: remoteChainsWrapper
        )
        mappingOperation.addDependency(remoteChainsWrapper.targetOperation)
        mappingOperation.addDependency(localChainsOperation)

        let saveOperation = createSaveOperation(mappingOperation: mappingOperation)
        saveOperation.addDependency(mappingOperation)

        let totalWrapper = remoteChainsWrapper
            .insertingHead(operations: [localChainsOperation])
            .insertingTail(operation: mappingOperation)
            .insertingTail(operation: saveOperation)

        execute(
            wrapper: totalWrapper,
            inOperationQueue: operationQueue,
            runningCallbackIn: nil
        ) { [weak self] result in
            switch result {
            case .success:
                try? self?.complete(result: .success(mappingOperation.extractNoCancellableResultData()))
            case let .failure(error):
                self?.complete(result: .failure(error))
            }
        }
    }

    // MARK: Private methods

    private func createMappingOperation(
        localChainsOperation: BaseOperation<[ChainModel]>,
        remoteChainsWrapper: CompoundOperationWrapper<[RemoteChainModel]>
    ) -> ClosureOperation<SyncModel> {
        ClosureOperation<SyncModel> {
            let localModels = try localChainsOperation.extractNoCancellableResultData()
            do {
                let remoteModels = try remoteChainsWrapper.targetOperation.extractNoCancellableResultData()

                self.logger.debug("[ChainSync] remote chains found \(remoteModels.count)")

                remoteModels.forEach { model in
                    self.logger.debug(
                        "[ChainSync] remote chain id=\(model.chainId) name=\(model.name) nodes=\(model.nodes.map(\.url))"
                    )
                }

                let newOrUpdated = remoteModels.enumerated().compactMap { index, object in
                    self.chainConverter.update(
                        localModel: localModels.first(where: { $0.chainId == object.chainId }),
                        remoteModel: object,
                        additionalAssets: [],
                        order: Int64(index)
                    )
                }

                let remoteIds = Set(remoteModels.map(\.chainId))
                let chainsToRemove = localModels
                    .filter { !remoteIds.contains($0.chainId) }

                return SyncModel(newOrUpdated: newOrUpdated, removed: chainsToRemove)
            } catch {
                self.logger.error("[ChainSync] Keeping the local chains because the remote ones are unavailable: \(error)")
                return SyncModel(newOrUpdated: localModels, removed: [])
            }
        }
    }

    private func createSaveOperation(
        mappingOperation: ClosureOperation<SyncModel>
    ) -> BaseOperation<Void> {
        repository.saveOperation {
            try mappingOperation.extractNoCancellableResultData().newOrUpdated
        } _: { try mappingOperation.extractNoCancellableResultData().removed.map(\.chainId) }
    }

    private func complete(result: Result<SyncModel, Error>) {
        switch result {
        case let .success(syncModel):
            logger.debug("Sync newOrUpdated: \(syncModel.newOrUpdated.count)")
            logger.debug("Sync removed: \(syncModel.removed.count)")

            let event = ChainSyncDidComplete(
                newOrUpdatedChains: syncModel.newOrUpdated,
                removedChains: syncModel.removed
            )

            eventCenter.notify(with: event)

            complete(nil)
        case let .failure(error):
            logger.error("Sync failed with error: \(error)")

            let event = ChainSyncDidFail(error: error)
            eventCenter.notify(with: event)

            complete(error)
        }

        resyncIfAsked()
    }

    private func resyncIfAsked() {
        let asked = mutex.withLock {
            let asked = resyncAfterCurrentSync
            resyncAfterCurrentSync = false
            return asked
        }
        if asked {
            syncUp()
        }
    }
}

// MARK: - AppEventVisiting

extension ChainSyncService: AppEventVisiting {
    /// A running sync may have read the chain config before it changed, so the chains sync again once it ends.
    func processStackChainConfigChanged(event _: StackChainConfigChanged) {
        let syncing = mutex.withLock {
            if isSyncing {
                resyncAfterCurrentSync = true
            }
            return isSyncing
        }
        if !syncing {
            syncUp()
        }
    }
}

// MARK: - ChainSyncServiceProtocol

extension ChainSyncService: ChainSyncServiceProtocol {
    func syncUpChains() {
        if getIsActive() {
            syncUp()
        } else {
            setup()
        }
    }

    func updateLocal(chain: ChainModel) {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        let operation = repository.saveOperation({ [chain] }, { [] })

        operationQueue.addOperation(operation)
    }
}
