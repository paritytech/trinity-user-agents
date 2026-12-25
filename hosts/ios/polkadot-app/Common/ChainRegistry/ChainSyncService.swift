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
    private var readiness: AnyCancellable?
    private var configApplied = true
    private var needsSync = true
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
        self.chainConverter = chainConverter
        self.repository = repository
        self.runtimeSyncService = runtimeSyncService
        self.settings = settings
        self.eventCenter = eventCenter
        self.operationQueue = operationQueue

        super.init(retryStrategy: retryStrategy, logger: logger)

        eventCenter.add(observer: self, dispatchIn: nil)
    }

    /// Syncs once the app has a valid configuration, and again only when the chains may have changed or a sync failed.
    func observeConfig(_ applied: some Publisher<Bool, Never>) {
        readiness = applied.sink { [weak self] ready in
            guard let self else { return }
            mutex.withLock {
                self.configApplied = ready
                if !ready { self.needsSync = true }
            }
            if ready { syncIfNeeded() }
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

        needsSync = false
        logger.debug("[ChainSync] Did start chains sync")

        pendingWrites.enter()
        syncTask = Task { [weak self, pendingWrites] in
            defer { pendingWrites.leave() }
            guard let self else { return }

            do {
                let syncModel = try await prepareSyncModel()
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
        // The stopped sync may have saved nothing, so the next applied config has to sync again.
        needsSync = true
    }

    // MARK: Private methods

    private func syncIfNeeded() {
        let shouldSync = mutex.withLock { configApplied && !isSyncing && needsSync }
        if shouldSync { syncUpChains() }
    }

    /// Reads the chains to save, and drops the runtime metadata that no longer matches them.
    private func prepareSyncModel() async throws -> SyncModel {
        let localModels = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        let stackChains: [StackChain]
        do {
            stackChains = try chainsSource.chains(installed: localModels)
        } catch let error as StackChainsSourceError {
            // Reading these again gives the same error. A failed read of the chain facts fails the sync and is retried.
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

        let newOrUpdated = remoteModels.enumerated().compactMap { index, model in
            chainConverter.update(
                localModel: localModels.first(where: { $0.chainId == model.chainId }),
                remoteModel: model,
                additionalAssets: [],
                order: Int64(index)
            )
        }

        let remoteIds = Set(remoteModels.map(\.chainId))
        let chainsToRemove = localModels
            .filter { !remoteIds.contains($0.chainId) }

        // A failed drop fails the sync, which keeps the local chains, still matching their caches, and is retried.
        let cacheRecord = try await dropStaleCaches(
            of: stackChains.map(\.hostChain),
            removed: chainsToRemove.map(\.chainId)
        )

        return SyncModel(newOrUpdated: newOrUpdated, removed: chainsToRemove, cacheRecord: cacheRecord)
    }

    /// Drops the runtime metadata of the `removed` chains and of those `staleChainCaches` names, and returns the core's
    /// new record, if it changed.
    private func dropStaleCaches(of chains: [HostChain], removed: [ChainModel.Id]) async throws -> String? {
        let stale = staleChainCaches(chains: chains, record: settings.string(for: .stackChainCacheKeys))
        let staleIds = stale.roles + removed
        if !staleIds.isEmpty {
            try await runtimeSyncService.removeMetadata(for: staleIds)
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
            // BaseSyncService ignores requests during a sync. Pick up any change since the chains were read.
            syncIfNeeded()
        case let .failure(error):
            logger.error("Sync failed with error: \(error)")

            let event = ChainSyncDidFail(error: error)
            eventCenter.notify(with: event)

            // The next applied config syncs at once, without waiting for the scheduled retry.
            mutex.withLock { needsSync = true }
            complete(error)
        }
    }
}

// MARK: - AppEventVisiting

extension ChainSyncService: AppEventVisiting {
    /// A running sync may have read the chain facts before they changed, so the chains sync again once it ends.
    func processStackChainFactsChanged(event _: StackChainFactsChanged) {
        let active = mutex.withLock {
            needsSync = true
            return isActive
        }
        if active { syncIfNeeded() }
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
