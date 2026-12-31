import Foundation
import TrUAPIHost

final class PolkadotSignInInteractor {
    @MainActor weak var presenter: PolkadotSignInInteractorOutputProtocol?

    private let pairedHosts: any PairedHostsProviding
    private let localNetworkPermissionService: LocalNetworkPermissionServicing
    private let url: URL
    private let logger: LoggerProtocol
    private let decision = AsyncStream.makeStream(of: Bool.self, bufferingPolicy: .bufferingOldest(1))

    init(
        pairedHosts: any PairedHostsProviding,
        localNetworkPermissionService: LocalNetworkPermissionServicing,
        url: URL,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.pairedHosts = pairedHosts
        self.localNetworkPermissionService = localNetworkPermissionService
        self.url = url
        self.logger = logger
    }
}

extension PolkadotSignInInteractor: PolkadotSignInInteractorInputProtocol {
    func setup() {
        Task {
            do {
                let outcome = try await pairedHosts.pair(deeplink: url.absoluteString, confirmer: self)
                await reportOutcome(outcome)
            } catch {
                logger.error("Pairing failed: \(error)")
                await reportError(error)
            }
        }
    }

    func answer(approved: Bool) {
        decision.continuation.yield(approved)
        decision.continuation.finish()
    }
}

extension PolkadotSignInInteractor: PairHostConfirming {
    func confirmPairing(with review: PairHostReview) async -> Bool {
        guard await reportReview(review) else { return false }
        await localNetworkPermissionService.requestPermissionIfNeeded()
        return await decision.stream.first { _ in true } ?? false
    }
}

@MainActor
private extension PolkadotSignInInteractor {
    func reportReview(_ review: PairHostReview) -> Bool {
        guard let presenter else { return false }
        presenter.didReceiveReview(review)
        return true
    }

    func reportOutcome(_ outcome: PairHostOutcome) {
        presenter?.didFinishPairing(with: outcome)
    }

    func reportError(_ error: Error) {
        presenter?.didFailToPair(with: error)
    }
}
