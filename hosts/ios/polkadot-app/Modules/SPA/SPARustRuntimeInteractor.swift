import struct TrUAPIHost.ProductId
import Foundation
import Operation_iOS
import Products

/// Rust-runtime SPA interactor: creates the runtime via the factory, attaches
/// the presentation view, and forwards the start URL to the presenter. All
/// setup logic lives in the runtime itself.
@MainActor
final class SPARustRuntimeInteractor {
    weak var presenter: SPAInteractorOutputProtocol?

    private let runtimeFactory: SPARuntimeFactoryProtocol
    private let presenceRegistry: ProductPresenceRegistering?
    private let configuration: SPAConfiguration
    private let logger: LoggerProtocol
    private let productRepository: AnyDataProviderRepository<Product>
    private let chatProviderFactory: ChatContactDataProviderMaking
    private let chainStatusProvider: ChainStatusProviding?

    private var runtime: SPARuntimeProtocol?
    private var jsEngine: JSEngineProtocol?
    // Held so the synchronous `hasChatEntry` can answer from the manifest without re-resolving.
    private var resolvedProduct: ResolvedProduct?
    private var servedContent: ProductContent?
    private var isServing = false
    private var presenceId: UUID?

    private var setupTask: Task<Void, Never>?
    private var openChatTask: Task<Void, Never>?
    private var reloadTask: Task<Void, Never>?
    private var chainStatusTask: Task<Void, Never>?

    init(
        runtimeFactory: SPARuntimeFactoryProtocol,
        presenceRegistry: ProductPresenceRegistering?,
        configuration: SPAConfiguration,
        logger: LoggerProtocol,
        productRepository: AnyDataProviderRepository<Product>,
        chatProviderFactory: ChatContactDataProviderMaking,
        chainStatusProvider: ChainStatusProviding?
    ) {
        self.runtimeFactory = runtimeFactory
        self.presenceRegistry = presenceRegistry
        self.configuration = configuration
        self.logger = logger
        self.productRepository = productRepository
        self.chatProviderFactory = chatProviderFactory
        self.chainStatusProvider = chainStatusProvider
    }

    deinit {
        setupTask?.cancel()
        openChatTask?.cancel()
        reloadTask?.cancel()
        chainStatusTask?.cancel()
        // Runtime ownership contract: the holder disposes before release.
        Task { [runtime] in await runtime?.dispose() }

        if let presenceId, let presenceRegistry {
            Task { @MainActor in presenceRegistry.unregister(presenceId) }
        }
    }
}

extension SPARustRuntimeInteractor: SPAInteractorInputProtocol {
    func setup(engine: JSEngineProtocol) {
        jsEngine = engine
        subscribeToChainStatus()

        startRuntime(engine: engine)
    }

    func retry() {
        guard let engine = jsEngine else { return }

        reloadTask?.cancel()
        let previousRuntime = runtime
        runtime = nil
        Task { await previousRuntime?.dispose() }

        startRuntime(engine: engine)
    }

    func reloadLatestBuild() {
        guard isServing else {
            presenter?.didRestartLoading()
            retry()
            return
        }

        guard servedContent != nil else {
            presenter?.didRequestReload()
            return
        }

        if let servedContentId, presenceRegistry?.applyPendingUpdate(of: servedContentId) == true {
            return
        }

        serveAppliedBuild()
    }

    func checkForNewBuild() {
        guard servedContent != nil else { return }

        presenceRegistry?.requestRefresh(of: configuration.productDomain)
    }

    func hasChatEntry() -> Bool {
        // Declared, or not offered: a product with no worker manifest has no chat surface here.
        resolvedProduct?.executables.worker?.serves(.chat) ?? false
    }

    func openChat() {
        guard openChatTask == nil else {
            return
        }

        openChatTask = Task { [weak self] in
            do {
                guard let extensionId = try await self?.enableProduct() else {
                    return
                }

                if let chatId = try await self?.waitProductChat(for: extensionId) {
                    self?.presenter?.didPrepareChat(chatId: chatId)
                }
            } catch {
                self?.logger.error("SPA(rust): Failed to open chat: \(error)")
            }

            guard !Task.isCancelled else {
                return
            }

            await MainActor.run { [weak self] in
                self?.openChatTask = nil
            }
        }
    }
}

private extension SPARustRuntimeInteractor {
    func subscribeToChainStatus() {
        guard let chainStatusProvider else { return }

        chainStatusTask = Task { [weak self, chainStatusProvider, logger] in
            do {
                for try await rows in chainStatusProvider.statusStream() {
                    self?.presenter?.didReceiveChainStatus(rows)
                }
            } catch {
                logger.error("SPA(rust): Chain status stream failed: \(error)")
            }
        }
    }

    func startRuntime(engine: JSEngineProtocol) {
        setupTask?.cancel()
        isServing = false
        servedContent = nil

        do {
            let newRuntime = try runtimeFactory.createRuntime(for: configuration.productId)
            runtime = newRuntime

            let onPhase = phaseHandler()
            setupTask = Task { [weak self] in
                do {
                    let start = try await newRuntime.start(with: engine, onPhase: onPhase)

                    guard !Task.isCancelled else { return }

                    self?.resolvedProduct = start.resolution.product
                    self?.presenter?.didRequestNavigation(to: start.url)
                    self?.didStartServing(start.resolution.content)
                } catch {
                    guard !Task.isCancelled else { return }

                    self?.logger.error("SPA(rust): Setup failed: \(error)")
                    self?.presenter?.didFail(error: error)
                }
            }
        } catch {
            logger.error("SPA(rust): Runtime creation failed: \(error)")
            presenter?.didFail(error: error)
        }
    }

    func enableProduct() async throws -> ChatExtension.Id {
        let product = Product(
            id: configuration.productDomain,
            name: resolvedProduct?.displayName ?? configuration.page.host.name
        )
        let extensionId = product.extensionId

        let existingProduct = try await productRepository
            .fetchOperation(by: { product.identifier }, options: RepositoryFetchOptions())
            .asyncExecute()

        if existingProduct == nil {
            try await productRepository.saveOperation({ [product] }, { [] }).asyncExecute()
        }

        return extensionId
    }

    func waitProductChat(for extensionId: ChatExtension.Id) async throws -> Chat.Id? {
        let provider = ProductChatStoreProvider.shared
        guard let store = try? provider.store() else {
            return nil
        }

        var checkedNative = false
        for try await rooms in store.roomListStream(productId: extensionId) {
            if let room = rooms.first {
                return room.chatId
            }

            if !checkedNative {
                checkedNative = true
                let stream = chatProviderFactory.subscribeChatsWithPredicate(
                    .roomChatsForExtension(extensionId)
                )
                for try await chats in stream {
                    if let native = chats.first(where: { !provider.isRustRoom($0.chatId) }) {
                        return native.chatId
                    }
                    break
                }
            }
        }

        return nil
    }
}

extension SPARustRuntimeInteractor: SPAProductReloading {
    var servedContentHash: String? {
        servedContent?.archive.contentHash
    }

    func serveAppliedBuild() {
        reloadTask?.cancel()
        reloadTask = Task { [weak self, runtime] in
            do {
                let served = try await runtime?.useLatestBuild()

                guard !Task.isCancelled else { return }

                self?.servedContent = served
                self?.presenter?.didRequestReload()
            } catch {
                guard !Task.isCancelled else { return }

                self?.logger.error("SPA(rust): Failed to serve the applied build: \(error)")
                self?.presenter?.didFail(error: error)
            }
        }
    }
}

private extension SPARustRuntimeInteractor {
    var servedContentId: ProductId? {
        try? servedContent?.contentId
    }

    func phaseHandler() -> ProductLoadPhaseHandler {
        { [weak self] phase in
            Task { @MainActor in self?.presenter?.didUpdateLoadPhase(phase) }
        }
    }

    func didStartServing(_ content: ProductContent?) {
        isServing = true
        servedContent = content

        guard servedContent != nil, presenceId == nil, let servedContentId else { return }

        presenceId = presenceRegistry?.register(
            productId: configuration.productDomain,
            contentId: servedContentId,
            displayName: resolvedProduct?.displayName ?? configuration.page.host.name,
            reloader: self
        )
    }
}
