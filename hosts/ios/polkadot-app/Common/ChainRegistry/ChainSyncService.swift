import Foundation
import Operation_iOS
import SubstrateSdk
import CommonService
import ChainRegistry
import EventCenter
import Combine
import TrUAPIHost

final class ChainSyncService: BaseSyncService {
    struct SyncModel {
        let newOrUpdated: [ChainModel]
        let removed: [ChainModel]
    }

    // MARK: Properties

    private let coreRemoteConfig: CoreRemoteConfigStoreProtocol
    private var readiness: AnyCancellable?
    private var subscription: NativeSubscription?
    private var observationTask: Task<Void, Never>?
    private var configApplied = true
    private var lastChains: String?
    private let pendingWrites = DispatchGroup()
    private let chainConverter: ChainModelConversionProtocol
    private let repository: AnyDataProviderRepository<ChainModel>
    private let eventCenter: EventCenterProtocol
    private let operationQueue: OperationQueue

    // MARK: Initial methods

    init(
        coreRemoteConfig: CoreRemoteConfigStoreProtocol,
        chainConverter: ChainModelConversionProtocol,
        repository: AnyDataProviderRepository<ChainModel>,
        eventCenter: EventCenterProtocol,
        operationQueue: OperationQueue,
        retryStrategy: ReconnectionStrategyProtocol = ExponentialReconnection(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.coreRemoteConfig = coreRemoteConfig
        self.chainConverter = chainConverter
        self.repository = repository
        self.eventCenter = eventCenter
        self.operationQueue = operationQueue

        super.init(retryStrategy: retryStrategy, logger: logger)
    }

    deinit {
        subscription?.cancel()
        observationTask?.cancel()
    }

    func observeConfig(_ applied: some Publisher<Bool, Never>) {
        let changes = RemoteConfigChanges()
        do {
            subscription = try coreRemoteConfig.observeChanges(observer: changes)
        } catch {
            logger.error("Chain configuration updates unavailable: \(error)")
        }
        readiness = applied.sink { [weak self] ready in
            guard let self else { return }
            mutex.withLock {
                self.configApplied = ready
                if !ready { self.lastChains = nil }
            }
            if ready { syncIfChanged() }
        }
        observationTask = Task { [weak self, changes] in
            for await _ in changes.updates.stream {
                self?.syncIfChanged()
            }
        }
    }

    func waitForPendingWrites() async {
        await withCheckedContinuation { continuation in
            pendingWrites.notify(queue: .global()) { continuation.resume() }
        }
    }

    override func performSyncUp() {
        guard configApplied else {
            completeImmediate(nil)
            return
        }

        let chains = coreRemoteConfig.text(.chainsV2)
        guard lastChains != chains || retryAttempt > 0 else {
            completeImmediate(nil)
            return
        }
        lastChains = chains
        logger.debug("[ChainSync] Did start chains sync")

        let localChainsOperation = repository.fetchAllOperation(with: .init())
        let mappingOperation = createMappingOperation(localChainsOperation: localChainsOperation, chains: chains)
        mappingOperation.addDependency(localChainsOperation)

        let saveOperation = createSaveOperation(mappingOperation: mappingOperation)
        saveOperation.addDependency(mappingOperation)

        let totalWrapper = CompoundOperationWrapper(
            targetOperation: saveOperation,
            dependencies: [localChainsOperation, mappingOperation]
        )

        pendingWrites.enter()
        execute(
            wrapper: totalWrapper,
            inOperationQueue: operationQueue,
            runningCallbackIn: nil
        ) { [weak self, pendingWrites] result in
            defer { pendingWrites.leave() }
            guard let self else { return }
            guard mutex.withLock({ self.configApplied }) else {
                complete(nil)
                return
            }
            complete(result: result.flatMap { Result { try mappingOperation.extractNoCancellableResultData() } })
        }
    }

    // MARK: Private methods

    private func syncIfChanged() {
        let shouldSync = mutex.withLock {
            configApplied && !isSyncing && lastChains != coreRemoteConfig.text(.chainsV2)
        }
        if shouldSync { syncUpChains() }
    }

    private func createMappingOperation(
        localChainsOperation: BaseOperation<[ChainModel]>,
        chains: String
    ) -> ClosureOperation<SyncModel> {
        ClosureOperation<SyncModel> {
            let localModels = try localChainsOperation.extractNoCancellableResultData()
            do {
                let remoteModels = try JSONDecoder().decode([RemoteChainModel].self, from: Data(chains.utf8))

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
                self.logger.error("Failed to decode chains_v2: \(error)")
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
            // BaseSyncService ignores requests during a sync. Pick up any change since the snapshot.
            syncIfChanged()
        case let .failure(error):
            logger.error("Sync failed with error: \(error)")

            let event = ChainSyncDidFail(error: error)
            eventCenter.notify(with: event)

            complete(error)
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

        guard configApplied else { return }

        let operation = repository.saveOperation({ [chain] }, { [] })
        pendingWrites.enter()
        operation.completionBlock = { [pendingWrites] in pendingWrites.leave() }
        operationQueue.addOperation(operation)
    }
}
