import Foundation
import Operation_iOS
import SubstrateSdk
import CommonService
import ChainRegistry
import EventCenter
import StructuredConcurrency
import Combine
@preconcurrency import Keystore_iOS
import TrUAPIHost

final class ChainSyncService: BaseSyncService {
    struct SyncModel {
        let newOrUpdated: [ChainModel]
        let removed: [ChainModel]
        /// The core's record of the caches that match these chains, when it changed.
        var cacheRecord: String?
    }

    // MARK: Properties

    private let chainsSource: StackChainsSourceProtocol
    private let coreRemoteConfig: CoreRemoteConfigStoreProtocol
    private var readiness: AnyCancellable?
    private var subscription: NativeSubscription?
    private var observationTask: Task<Void, Never>?
    private var configApplied = true
    private var lastChains: String?
    private let pendingWrites = DispatchGroup()
    private let chainConverter: ChainModelConversionProtocol
    private let repository: AnyDataProviderRepository<ChainModel>
    private let runtimeSyncService: RuntimeSyncServiceProtocol
    private let settings: SettingsManagerProtocol
    private let eventCenter: EventCenterProtocol
    private let operationQueue: OperationQueue
    private var syncTask: Task<Void, Never>?

    // MARK: Initial methods

    init(
        chainsSource: StackChainsSourceProtocol,
        coreRemoteConfig: CoreRemoteConfigStoreProtocol,
        chainConverter: ChainModelConversionProtocol,
        repository: AnyDataProviderRepository<ChainModel>,
        runtimeSyncService: RuntimeSyncServiceProtocol,
        settings: SettingsManagerProtocol,
        eventCenter: EventCenterProtocol,
        operationQueue: OperationQueue,
        retryStrategy: ReconnectionStrategyProtocol = ExponentialReconnection(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.chainsSource = chainsSource
        self.coreRemoteConfig = coreRemoteConfig
        self.chainConverter = chainConverter
        self.repository = repository
        self.runtimeSyncService = runtimeSyncService
        self.settings = settings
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

        pendingWrites.enter()
        syncTask = Task { [weak self, pendingWrites] in
            defer { pendingWrites.leave() }
            guard let self else { return }

            do {
                let syncModel = try await fetchSyncModel(chainList: chains)
                let removedIds = syncModel.removed.map(\.chainId)
                try await repository.saveOperation({ syncModel.newOrUpdated }, { removedIds }).asyncExecute()
                // Stored only once the chains are saved. If the save fails, the chains still in the database could fill
                // the caches again, and the next sync has to drop them.
                if let cacheRecord = syncModel.cacheRecord {
                    settings.set(string: cacheRecord, for: .stackChainCacheKeys)
                }
                try Task.checkCancellation()
                complete(result: .success(syncModel))
            } catch {
                // The sync that replaces a stopped one reports its own result.
                guard !Task.isCancelled else { return }

                complete(result: .failure(error))
            }
        }
    }

    override func stopSyncUp() {
        syncTask?.cancel()
        syncTask = nil
        // The stopped sync may have saved nothing, so the next one runs even if the list is the same.
        lastChains = nil
    }

    // MARK: Private methods

    private func syncIfChanged() {
        let shouldSync = mutex.withLock {
            configApplied && !isSyncing && lastChains != coreRemoteConfig.text(.chainsV2)
        }
        if shouldSync { syncUpChains() }
    }

    private func fetchSyncModel(chainList: String) async throws -> SyncModel {
        let localModels = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        let stackChains: [StackChain]
        do {
            stackChains = try chainsSource.chains(chainList: chainList)
        } catch {
            logger.error("[ChainSync] Keeping the local chains because the remote ones are unavailable: \(error)")
            return SyncModel(newOrUpdated: localModels, removed: [])
        }
        let remoteModels = stackChains.map(\.model)

        logger.debug("[ChainSync] remote chains found \(remoteModels.count)")

        remoteModels.forEach { model in
            logger.debug(
                "[ChainSync] remote chain id=\(model.chainId) name=\(model.name) nodes=\(model.nodes.map(\.url))"
            )
        }

        let newOrUpdated = stackChains.enumerated().compactMap { index, chain in
            updatedModel(
                of: chain,
                localModel: localModels.first(where: { $0.chainId == chain.model.chainId }),
                order: Int64(index)
            )
        }

        let remoteIds = Set(remoteModels.map(\.chainId))
        let chainsToRemove = localModels
            .filter { !remoteIds.contains($0.chainId) }

        // A failed drop fails the sync, which keeps the local chains, still matching their caches, and is retried.
        let cacheRecord = try await dropStaleCaches(of: stackChains.map(\.hostChain))

        return SyncModel(newOrUpdated: newOrUpdated, removed: chainsToRemove, cacheRecord: cacheRecord)
    }

    /// The model to save for `chain`, or `nil` when there is nothing to save.
    private func updatedModel(of chain: StackChain, localModel: ChainModel?, order: Int64) -> ChainModel? {
        let updated = chainConverter.update(
            localModel: localModel,
            remoteModel: chain.model,
            additionalAssets: [],
            order: order
        )
        guard !chain.hasEntry, let updated else {
            return updated
        }
        guard let localModel else {
            // The launch waits for the chains of these assets, and the wallet, the chats and Coinage need the assets.
            // Without them the launch has to stop at the setup error, where the user can retry.
            let neededAssets = [AppConfig.Assets.mainAsset, AppConfig.Assets.pgasAsset]
            return neededAssets.contains { $0.chainId == updated.chainId } ? nil : updated
        }
        let model = updated.keepingEntryFields(of: localModel)
        return model != localModel ? model : nil
    }

    /// Drops the runtime metadata of the chains `staleChainCaches` names, and returns the core's new record, if it
    /// changed.
    private func dropStaleCaches(of chains: [HostChain]) async throws -> String? {
        let stale = staleChainCaches(chains: chains, record: settings.string(for: .stackChainCacheKeys))
        if !stale.chainIds.isEmpty {
            try await runtimeSyncService.removeMetadata(for: stale.chainIds)
        }
        return stale.record
    }

    private func complete(result: Result<SyncModel, Error>) {
        guard mutex.withLock({ configApplied }) else {
            complete(nil)
            return
        }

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

private extension ChainModel {
    /// This chain with everything a Remote Config entry gives, such as the name and assets, taken from `chain`.
    func keepingEntryFields(of chain: ChainModel) -> ChainModel {
        ChainModel(
            chainId: chainId,
            parentId: parentId,
            name: chain.name,
            assets: chain.assets,
            nodes: nodes,
            nodeSwitchStrategy: nodeSwitchStrategy,
            addressPrefix: chain.addressPrefix,
            explicitGenesisHash: explicitGenesisHash,
            types: chain.types,
            icon: chain.icon,
            options: chain.options,
            externalApis: externalApis,
            explorers: chain.explorers,
            order: order,
            additional: chain.additional,
            syncMode: syncMode
        )
    }
}
