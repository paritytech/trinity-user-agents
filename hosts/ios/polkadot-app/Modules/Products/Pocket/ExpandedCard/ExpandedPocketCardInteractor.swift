import Foundation
import Products
import enum TrUAPIHost.ExpandedCardCoverOutcome

@MainActor
final class ExpandedPocketCardInteractor {
    weak var presenter: ExpandedPocketCardInteractorOutputProtocol?

    private let runtimeFactory: ExpandedPocketCardRuntimeMaking
    private let presenceRegistry: ProductPresenceRegistering?
    private let configuration: SPAConfiguration
    private let logger: LoggerProtocol

    private var runtime: SPARuntimeProtocol?
    private var servedContent: ProductContent?
    private var presenceId: UUID?

    private var setupTask: Task<Void, Never>?
    private var reloadTask: Task<Void, Never>?

    init(
        runtimeFactory: ExpandedPocketCardRuntimeMaking,
        presenceRegistry: ProductPresenceRegistering?,
        configuration: SPAConfiguration,
        logger: LoggerProtocol
    ) {
        self.runtimeFactory = runtimeFactory
        self.presenceRegistry = presenceRegistry
        self.configuration = configuration
        self.logger = logger
    }

    deinit {
        setupTask?.cancel()
        reloadTask?.cancel()
        Task { [runtime] in await runtime?.dispose() }

        if let presenceId, let presenceRegistry {
            Task { @MainActor in presenceRegistry.unregister(presenceId) }
        }
    }
}

extension ExpandedPocketCardInteractor: ExpandedPocketCardInteractorInputProtocol {
    func setup(engine: JSEngineProtocol) {
        startRuntime(engine: engine)
    }

    func checkForNewBuild() {
        guard servedContent != nil else { return }

        presenceRegistry?.requestRefresh(of: configuration.productDomain)
    }
}

extension ExpandedPocketCardInteractor: ExpandedCardCovering {
    func setCardCovered(_ covered: Bool) -> ExpandedCardCoverOutcome {
        presenter?.didRequestCardCovered(covered) ?? .notPresented
    }
}

extension ExpandedPocketCardInteractor: SPAProductReloading {
    var servedContentHash: String? {
        servedContent?.archive.contentHash
    }

    func serveAppliedBuild() {
        reloadTask?.cancel()
        reloadTask = Task { [weak self, runtime] in
            do {
                let served = try await runtime?.useLatestBuild()

                guard !Task.isCancelled else { return }

                self?.didServe(served)
                self?.presenter?.didRequestReload()
            } catch {
                guard !Task.isCancelled else { return }

                self?.logger.error("Expanded card: failed to serve the applied build: \(error)")
                self?.presenter?.didFail(error: error)
            }
        }
    }
}

private extension ExpandedPocketCardInteractor {
    func startRuntime(engine: JSEngineProtocol) {
        let onPhase = phaseHandler()
        setupTask = Task { [weak self] in
            do {
                guard let newRuntime = try await self?.makeRuntime() else { return }
                guard !Task.isCancelled else {
                    await newRuntime.dispose()
                    return
                }
                self?.runtime = newRuntime
                let start = try await newRuntime.start(with: engine, onPhase: onPhase)
                guard !Task.isCancelled else { return }
                self?.presenter?.didRequestNavigation(to: start.url)
                self?.didServe(start.resolution.content)
            } catch is CancellationError {
                // Torn down with the card, so there is no one to report to.
            } catch {
                guard !Task.isCancelled else { return }
                self?.logger.error("Expanded card: setup failed: \(error)")
                self?.presenter?.didFail(error: error)
            }
        }
    }

    func makeRuntime() async throws -> SPARuntimeProtocol {
        try await runtimeFactory.makeRuntime(card: self)
    }

    func phaseHandler() -> ProductLoadPhaseHandler {
        { [weak self] phase in
            Task { @MainActor in self?.presenter?.didUpdateLoadPhase(phase) }
        }
    }

    func didServe(_ content: ProductContent?) {
        servedContent = content

        guard presenceId == nil, let content, let contentId = try? content.contentId else { return }

        presenceId = presenceRegistry?.register(
            productId: configuration.productDomain,
            contentId: contentId,
            displayName: content.resolved.displayName,
            reloader: self
        )
    }
}
