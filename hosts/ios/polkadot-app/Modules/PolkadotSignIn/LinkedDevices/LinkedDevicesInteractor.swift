import Foundation
import TrUAPIHost

final class LinkedDevicesInteractor {
    weak var presenter: LinkedDevicesInteractorOutputProtocol?

    private let pairedHosts: any PairedHostsProviding

    private var devicesSubscriptionTask: Task<Void, Never>?

    init(pairedHosts: any PairedHostsProviding) {
        self.pairedHosts = pairedHosts
    }

    deinit {
        unsubscribeFromDevices()
    }
}

extension LinkedDevicesInteractor: LinkedDevicesInteractorInputProtocol {
    func setup() {
        subscribeToDevices()
    }
}

private extension LinkedDevicesInteractor {
    func subscribeToDevices() {
        devicesSubscriptionTask = Task { [weak self] in
            guard let sequence = self?.pairedHosts.observeHosts() else {
                return
            }
            for await hosts in sequence {
                await self?.reportHosts(hosts)
            }
        }
    }

    func unsubscribeFromDevices() {
        devicesSubscriptionTask?.cancel()
        devicesSubscriptionTask = nil
    }

    @MainActor
    func reportHosts(_ hosts: [PairedHost]) {
        presenter?.didReceiveHosts(hosts)
    }
}
