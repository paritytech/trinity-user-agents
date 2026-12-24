import AsyncExtensions
import FoundationExt
import TrUAPIHost

/// Reports each stack status the core sends, and each time the app becomes active while the dashboard's services run.
final class StackNoticeInteractor {
    weak var presenter: StackNoticeInteractorOutputProtocol?

    private let appStateStreamFactory: ApplicationStateStreamFactory
    private let statuses = AsyncBufferedChannel<StackStatus>()

    // Not stopped by throttle, so the tracker knows the current status when the services start again.
    private var statusDelivery: Task<Void, Never>?
    private var activationObservation: Task<Void, Never>?

    init(appStateStreamFactory: ApplicationStateStreamFactory) {
        self.appStateStreamFactory = appStateStreamFactory
    }

    deinit {
        statusDelivery?.cancel()
        activationObservation?.cancel()
    }
}

extension StackNoticeInteractor: StackStatusReceiving {
    func receive(status: StackStatus) {
        statuses.send(status)
    }
}

extension StackNoticeInteractor: StackNoticeInteractorInputProtocol {
    func setup() {
        if statusDelivery == nil {
            statusDelivery = Task { [weak self, statuses] in
                for await status in statuses {
                    await self?.presenter?.didReceive(status: status)
                }
            }
        }

        guard activationObservation == nil else { return }

        let activations = appStateStreamFactory.stream(for: .didBecomeActive)
        activationObservation = Task { [weak self] in
            for await _ in activations {
                await self?.presenter?.didBecomeActive()
            }
        }
    }

    func throttle() {
        activationObservation?.cancel()
        activationObservation = nil
    }
}
