import Foundation
import os
import TrUAPIHost

final class PolkadotSignInInteractor: @unchecked Sendable {
    weak var presenter: PolkadotSignInInteractorOutputProtocol?

    private let pairedHosts: any PairedHostsProviding
    private let localNetworkPermissionService: LocalNetworkPermissionServicing
    private let url: URL
    private let logger: LoggerProtocol
    private let pendingAnswer = OSAllocatedUnfairLock<CheckedContinuation<Bool, Never>?>(initialState: nil)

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
        let continuation = pendingAnswer.withLock { pendingAnswer in
            defer { pendingAnswer = nil }
            return pendingAnswer
        }
        continuation?.resume(returning: approved)
    }
}

extension PolkadotSignInInteractor: PairHostConfirming {
    func confirmPairing(with review: PairHostReview) async -> Bool {
        await withCheckedContinuation { continuation in
            pendingAnswer.withLock { $0 = continuation }
            Task { await reportReview(review) }
        }
    }
}

@MainActor
private extension PolkadotSignInInteractor {
    func reportReview(_ review: PairHostReview) async {
        guard let presenter else {
            // Nobody is left to answer, and a review left open holds every later pairing off.
            return answer(approved: false)
        }
        presenter.didReceiveReview(review)
        await localNetworkPermissionService.requestPermissionIfNeeded()
    }

    func reportOutcome(_ outcome: PairHostOutcome) {
        presenter?.didFinishPairing(with: outcome)
    }

    func reportError(_ error: Error) {
        presenter?.didFailToPair(with: error)
    }
}
