import Foundation
import TrUAPIHost
import Products
import ChainRegistry
import Foundation_iOS
import FoundationExt
import SubstrateSdk
import BulletinChain
import DesignSystem

/// Shared dependencies for opening one product execution off the process-wide
/// ``TrUAPIHostRuntime``. Embedded by both the SPA and chat rust runtime
/// factories. Session activation lives on the shared runtime, so no session
/// data is held here.
struct RustRuntimeEnvironment {
    let runtime: TrUAPIHostRuntime
    let chainRegistry: ChainRegistryProtocol
    let notificationScheduler: ProductNotificationScheduling
    let gameReminders: ProductGameReminderScheduling?
    let ipfsFetcher: IpfsFetching
    let hostProvider: ProductHostProviding
    let themeManager: ThemeManagerProtocol
    let logger: CoreEventLoggerProtocol

    /// The rust pieces a runtime needs: the opened execution and its chain
    /// connection pool for lifecycle control.
    struct ExecutionModel {
        let execution: TrUAPIProductExecutionProtocol
        let chainConnections: TrUAPIChainConnecting
        let osPermissionAsker: OSPermissionAsking

        /// Start the localhost ws-bridge and return the bootstrap script to
        /// inject. Called from the runtime's `start`; opening the execution
        /// (``makeSPAExecution``/``makeWorkerExecution``) stays side-effect free.
        /// The local session is activated once on the shared runtime, not here.
        func startBridge() throws -> String {
            let endpoint = try execution.startWsBridge(bindPort: 0)
            return LocalhostBridgeBootstrap.script(
                port: endpoint.port,
                token: endpoint.token
            )
        }
    }

    /// Open an SPA execution for `productId`. No ws-bridge start; that happens
    /// in the runtime's `start` via ``ExecutionModel/startBridge()``. The
    /// execution retains the bridge (callback retainer) and the bridge retains
    /// the pool, so holding `ExecutionModel` pins the whole chain.
    func makeSPAExecution(
        productId: ProductId,
        routers: ProductRoutersFacadeProtocol
    ) throws -> ExecutionModel {
        try makeExecution(productId: productId, routers: routers, purpose: .app)
    }

    /// A Widget execution even for an app archive, so the page can call `ExpandedCard`.
    func makeExpandedCardExecution(
        productId: ProductId,
        routers: ProductRoutersFacadeProtocol,
        card: any ExpandedCardCovering
    ) throws -> ExecutionModel {
        try makeExecution(productId: productId, routers: routers, purpose: .expandedCard(card: card))
    }

    /// Open `productId`'s one Worker execution. The core keeps a single Worker
    /// execution per product and closes the previous one when another opens, so
    /// every modality is served from this one: the chat bridge is handed over
    /// here rather than attached afterwards, because the worker may post a chat
    /// message as soon as it connects.
    func makeWorkerExecution(
        productId: ProductId,
        routers: ProductRoutersFacadeProtocol,
        chatMessaging: ProductChatSurface
    ) throws -> ExecutionModel {
        try makeExecution(
            productId: productId,
            routers: routers,
            purpose: .worker(chatMessaging: chatMessaging)
        )
    }
}

/// What one execution serves, which decides the bridge the core calls back on.
enum ExecutionPurpose {
    case app
    case expandedCard(card: any ExpandedCardCovering)
    /// The product's one worker, serving its chat bot and its Pocket cards.
    case worker(chatMessaging: ProductChatSurface)
}

private extension RustRuntimeEnvironment {
    func makeExecution(
        productId: ProductId,
        routers: ProductRoutersFacadeProtocol,
        purpose: ExecutionPurpose
    ) throws -> ExecutionModel {
        let chainConnections = TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: ApplicationHandler(),
            dateProvider: NowDateProvider()
        )

        let osPermissionAsker = OSPermissionAsker()
        let dependencies = makeBridgeDependencies(
            productId: productId,
            routers: routers,
            chainConnections: chainConnections,
            osPermissionAsker: osPermissionAsker
        )

        let bridges = purpose.makeBridges(
            dependencies: dependencies,
            chatInstalled: ProductChatStoreProvider.shared.isInstalled(on: runtime)
        )

        let execution = try runtime.openProductExecution(
            bridge: bridges.host,
            configuration: ProductExecutionConfig(productId: productId, executionKind: purpose.executionKind),
            chat: bridges.chat,
            game: gameReminders == nil ? nil : bridges.host
        )

        bridges.host.attach(execution)
        if case let .worker(surface) = purpose, bridges.chat != nil {
            surface.attach(execution)
        }

        return ExecutionModel(
            execution: execution,
            chainConnections: chainConnections,
            osPermissionAsker: osPermissionAsker
        )
    }

    func makeBridgeDependencies(
        productId: ProductId,
        routers: ProductRoutersFacadeProtocol,
        chainConnections: TrUAPIChainConnecting,
        osPermissionAsker: OSPermissionAsker
    ) -> RustProductExecutionBridge.Dependencies {
        RustProductExecutionBridge.Dependencies(
            productId: productId,
            permissionGuard: ProductPermissionGuard.create(
                router: routers.productsRouter,
                osAsker: osPermissionAsker
            ),
            osPermissionAsker: osPermissionAsker,
            notificationScheduler: notificationScheduler,
            gameReminders: gameReminders,
            reminderPermissionAsker: osPermissionAsker,
            navigationRouter: routers.navigationRouter,
            chainRegistry: chainRegistry,
            chainConnections: chainConnections,
            productStorage: TrUAPILocalStorage.createProductLocalStorage(productId: productId),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(),
            confirmationPresenter: TrUAPIConfirmationPresenter(routerFacade: routers),
            preimageCache: TrUAPIPreimageCache { [logger, ipfsFetcher] key in
                do {
                    return try await ipfsFetcher.lookupBy(rawHash: key)
                } catch {
                    logger.error("[truapi] preimage fetch failed for \(key.toHex()): \(error)")
                    return nil
                }
            },
            hostProvider: hostProvider,
            themeManager: themeManager,
            logger: logger
        )
    }
}

extension ExecutionPurpose {
    var executionKind: ExecutableKind {
        switch self {
        case .app: .app
        case .expandedCard: .widget
        case .worker: .worker
        }
    }
}

extension ExecutionPurpose {
    /// A worker's bridge also answers its chat callbacks, so it is handed back twice.
    func makeBridges(
        dependencies: RustProductExecutionBridge.Dependencies,
        chatInstalled: Bool
    ) -> (host: RustProductExecutionBridge, chat: RustChatExecutionBridge?) {
        switch self {
        case .app:
            return (RustProductExecutionBridge(dependencies: dependencies), nil)
        case let .expandedCard(card):
            return (RustProductExecutionBridge(dependencies: dependencies, card: card), nil)
        case let .worker(chatMessaging):
            // A chat bridge without a store would enable the native storage callbacks.
            guard chatInstalled else { return (RustProductExecutionBridge(dependencies: dependencies), nil) }
            let chat = RustChatExecutionBridge(dependencies: dependencies, chatMessaging: chatMessaging)
            return (chat, chat)
        }
    }
}
