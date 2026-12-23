import Foundation

final class DeviceTransferRequestInteractor {
    weak var presenter: DeviceTransferRequestInteractorOutputProtocol?

    private let listener: DeviceTransferRequestListening
    private let servicesFactory: DeviceTransferSenderServicesMaking
    private let activityCounter: PendingCoinageActivityCounting
    private let logger: LoggerProtocol
    private var requestTask: Task<Void, Never>?

    init(
        listener: DeviceTransferRequestListening,
        servicesFactory: DeviceTransferSenderServicesMaking,
        activityCounter: PendingCoinageActivityCounting,
        logger: LoggerProtocol
    ) {
        self.listener = listener
        self.servicesFactory = servicesFactory
        self.activityCounter = activityCounter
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

    /// A count that can't be read doesn't hold the transfer back.
    func countPendingActivity() {
        Task { [weak self, activityCounter, logger] in
            let activity: PendingCoinageActivity
            do {
                activity = try await activityCounter.countPendingActivity()
            } catch {
                logger.error("Pending coinage activity can't be counted: \(error)")
                activity = PendingCoinageActivity(receiving: 0, txOperations: 0)
            }
            self?.presenter?.didReceive(pendingActivity: activity)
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
