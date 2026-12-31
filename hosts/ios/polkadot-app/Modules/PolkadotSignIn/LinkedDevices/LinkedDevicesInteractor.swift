import Foundation

final class LinkedDevicesInteractor {
    @MainActor weak var presenter: LinkedDevicesInteractorOutputProtocol?

    private let pairedHosts: any PairedHostsProviding

    private var devicesSubscriptionTask: Task<Void, Never>?

    init(pairedHosts: any PairedHostsProviding) {
        self.pairedHosts = pairedHosts
    }

    deinit {
        devicesSubscriptionTask?.cancel()
    }
}

extension LinkedDevicesInteractor: LinkedDevicesInteractorInputProtocol {
    func setup() {
        devicesSubscriptionTask = Task { [weak self, pairedHosts] in
            for await hosts in pairedHosts.observeHosts() {
                await self?.presenter?.didReceiveHosts(hosts)
            }
        }
    }
}
