import Foundation
import TrUAPIHost

final class RemoveDeviceInteractor {
    weak var presenter: RemoveDeviceInteractorOutputProtocol?

    private let pairedHosts: any PairedHostsProviding
    private let logger: LoggerProtocol

    init(
        pairedHosts: any PairedHostsProviding,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.pairedHosts = pairedHosts
        self.logger = logger
    }
}

extension RemoveDeviceInteractor: RemoveDeviceInteractorInputProtocol {
    func removeDevice(_ peer: PairedSsoPeer) {
        Task { [weak self, pairedHosts] in
            do {
                try await pairedHosts.unpair(peer: peer)
                await self?.reportSuccess()
            } catch UnpairHostError.NotPaired {
                // The device disconnected while its removal was being confirmed.
                await self?.reportSuccess()
            } catch {
                self?.logger.error("Failed to remove device: \(error)")
                await self?.reportFailure(error)
            }
        }
    }
}

private extension RemoveDeviceInteractor {
    @MainActor
    func reportSuccess() {
        presenter?.didRemoveDevice()
    }

    @MainActor
    func reportFailure(_ error: Error) {
        presenter?.didFailToRemoveDevice(error: error)
    }
}
