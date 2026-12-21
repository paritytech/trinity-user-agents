import Foundation
import Operation_iOS
import SubstrateSdk
import CommonService
import ChainRegistry
import EventCenter
import StructuredConcurrency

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
    }

    override func performSyncUp() {
        logger.debug("[ChainSync] Did start chains sync")

        Task { [weak self] in
            guard let self else { return }

            do {
                let syncModel = try await fetchSyncModel()
                let removedIds = syncModel.removed.map(\.chainId)
                try await repository.saveOperation({ syncModel.newOrUpdated }, { removedIds }).asyncExecute()
                complete(result: .success(syncModel))
            } catch {
                complete(result: .failure(error))
            }
        }
    }

    // MARK: Private methods

    private func fetchSyncModel() async throws -> SyncModel {
        let localModels = try await repository.fetchAllOperation(with: .init()).asyncExecute()
        do {
            let remoteModels = try await chainsSource.chains()

            logger.debug("[ChainSync] remote chains found \(remoteModels.count)")

            remoteModels.forEach { model in
                logger.debug(
                    "[ChainSync] remote chain id=\(model.chainId) name=\(model.name) nodes=\(model.nodes.map(\.url))"
                )
            }

            let newOrUpdated = remoteModels.enumerated().compactMap { index, object in
                chainConverter.update(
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
            logger.error("[ChainSync] Keeping the local chains because the remote ones are unavailable: \(error)")
            return SyncModel(newOrUpdated: localModels, removed: [])
        }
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
