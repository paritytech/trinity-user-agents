import Foundation
import Products

final class BrowseInteractor: BrowseInteractorInputProtocol {
    private let hostProvider: ProductHostProviding
    weak var presenter: BrowseInteractorOutputProtocol?

    init(hostProvider: ProductHostProviding) {
        self.hostProvider = hostProvider
    }

    func resolveBrowseHost() {
        Task { [weak self] in
            guard let self else { return }

            await notify(host: hostProvider.host(label: AppConfig.DotNs.dotNsBrowse))
        }
    }
}

// MARK: - Private

private extension BrowseInteractor {
    @MainActor
    func notify(host: ProductHost?) {
        if let host {
            presenter?.didResolve(host: host)
        } else {
            presenter?.didFailResolving()
        }
    }
}
