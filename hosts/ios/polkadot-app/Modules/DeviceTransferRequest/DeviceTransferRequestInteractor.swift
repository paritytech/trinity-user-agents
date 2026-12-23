import Foundation

final class DeviceTransferRequestInteractor {
    weak var presenter: DeviceTransferRequestInteractorOutputProtocol?

    private let listener: DeviceTransferRequestListening
    private let servicesFactory: DeviceTransferSenderServicesMaking
    private let activityCounter: PendingCoinageActivityCounting
    private let nftMovesCounter: NftMovesCounting
    private let logger: LoggerProtocol
    private var requestTask: Task<Void, Never>?

    init(
        listener: DeviceTransferRequestListening,
        servicesFactory: DeviceTransferSenderServicesMaking,
        activityCounter: PendingCoinageActivityCounting,
        nftMovesCounter: NftMovesCounting,
        logger: LoggerProtocol
    ) {
        self.listener = listener
        self.servicesFactory = servicesFactory
        self.activityCounter = activityCounter
        self.nftMovesCounter = nftMovesCounter
        self.logger = logger
    }

    deinit {
        requestTask?.cancel()
    }
}

extension DeviceTransferRequestInteractor: DeviceTransferRequestInteractorInputProtocol {
    func setup() {
        requestTask = Task { [weak self, listener, logger] in
            do {
                for try await request in await listener.pendingRequest {
                    self?.presenter?.didReceive(pendingRequest: request)
                }
            } catch {
                logger.error("Device transfer request stream failed: \(error)")
            }
        }
    }

    func checkPendingActivity() {
        Task { [weak self] in
            guard let self else { return }
            let hasCoinageActivity = await hasCoinageActivity()
            let hasNftMoves = await hasNftMoves()
            presenter?.didReceive(hasPendingActivity: hasCoinageActivity || hasNftMoves)
        }
    }

    func decline(_ request: DeviceTransferRequest) {
        do {
            let services = try servicesFactory.makeSenderServices(core: nil)
            Task { [weak self] in
                await services.coordinator.reject(request)
                self?.presenter?.didDecline()
            }
        } catch {
            logger.error("Device transfer services can't be built to decline: \(error)")
            presenter?.didDecline()
        }
    }
}

/// Activity that can't be counted doesn't hold the transfer back.
private extension DeviceTransferRequestInteractor {
    func hasCoinageActivity() async -> Bool {
        do {
            return try await !activityCounter.countPendingActivity().isEmpty
        } catch {
            logger.error("Pending coinage activity can't be counted: \(error)")
            return false
        }
    }

    func hasNftMoves() async -> Bool {
        do {
            return try await nftMovesCounter.countMovesInFlight() > 0
        } catch {
            logger.error("Pending NFT moves can't be counted: \(error)")
            return false
        }
    }
}
