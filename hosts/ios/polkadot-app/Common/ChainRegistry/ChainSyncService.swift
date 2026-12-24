import Foundation
import Operation_iOS
import SubstrateSdk
import CommonService
import ChainRegistry
import EventCenter
import StructuredConcurrency
import SubstrateStorageSubscription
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
    private let chainConverter: ChainModelConversionProtocol
    private let repository: AnyDataProviderRepository<ChainModel>
    private let runtimeMetadataRepository: AnyDataProviderRepository<RuntimeMetadataItem>
    private let storageRepository: AnyDataProviderRepository<ChainStorageItem>
    private let settings: SettingsManagerProtocol
    private let eventCenter: EventCenterProtocol
    private let operationQueue: OperationQueue
    private var resyncAfterCurrentSync = false
    private var syncTask: Task<Void, Never>?

    // MARK: Initial methods

    init(
        chainsSource: StackChainsSourceProtocol,
        chainConverter: ChainModelConversionProtocol,
        repository: AnyDataProviderRepository<ChainModel>,
        runtimeMetadataRepository: AnyDataProviderRepository<RuntimeMetadataItem>,
        storageRepository: AnyDataProviderRepository<ChainStorageItem>,
        settings: SettingsManagerProtocol,
        eventCenter: EventCenterProtocol,
        operationQueue: OperationQueue,
        retryStrategy: ReconnectionStrategyProtocol = ExponentialReconnection(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.chainsSource = chainsSource
        self.chainConverter = chainConverter
        self.repository = repository
        self.runtimeMetadataRepository = runtimeMetadataRepository
        self.storageRepository = storageRepository
        self.settings = settings
        self.eventCenter = eventCenter
        self.operationQueue = operationQueue

        super.init(retryStrategy: retryStrategy, logger: logger)

        eventCenter.add(observer: self, dispatchIn: nil)
    }

    override func performSyncUp() {
        logger.debug("[ChainSync] Did start chains sync")

        syncTask = Task { [weak self] in
            guard let self else { return }

            do {
                let syncModel = try await fetchSyncModel()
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
    }

    // MARK: Private methods

    private func fetchSyncModel() async throws -> SyncModel {
        let localModels = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        do {
            let stackChains = try chainsSource.chains(installed: localModels)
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

            // A failed drop keeps the local chains, which still match their caches.
            let cacheRecord = try await dropStaleCaches(of: stackChains.map(\.hostChain))

            return SyncModel(newOrUpdated: newOrUpdated, removed: chainsToRemove, cacheRecord: cacheRecord)
        } catch {
            try Task.checkCancellation()

            logger.error("[ChainSync] Keeping the local chains because the remote ones are unavailable: \(error)")
            return SyncModel(newOrUpdated: localModels, removed: [])
        }
    }

    /// The model to save for `chain`, or `nil` when there is nothing to save.
    private func updatedModel(of chain: StackChain, localModel: ChainModel?, order: Int64) -> ChainModel? {
        let updated = chainConverter.update(
            localModel: localModel,
            remoteModel: chain.model,
            additionalAssets: [],
            order: order
        )
        guard localModel == nil, !chain.hasEntry, let updated else {
            return updated
        }
        // The launch waits for the chains of these assets, and the wallet, the chats and Coinage need the assets.
        // Without them the launch has to stop at the setup error, where the user can retry.
        let neededAssets = [AppConfig.Assets.mainAsset, AppConfig.Assets.pgasAsset]
        return neededAssets.contains { $0.chainId == updated.chainId } ? nil : updated
    }

    /// Drops the cached data of the chains `staleChainCaches` names, and returns the core's new record, if it changed.
    /// The storage cache is keyed by a hash of chain id and storage key, so it is dropped whole.
    private func dropStaleCaches(of chains: [HostChain]) async throws -> String? {
        let stale = staleChainCaches(chains: chains, record: settings.string(for: .stackChainCacheKeys))
        if !stale.chainIds.isEmpty {
            try await runtimeMetadataRepository.saveOperation({ [] }, { stale.chainIds }).asyncExecute()
            try await storageRepository.deleteAllOperation().asyncExecute()
        }
        return stale.record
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
    /// A running sync may have read the chain facts before they changed, so the chains sync again once it ends.
    func processStackChainFactsChanged(event _: StackChainFactsChanged) {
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
