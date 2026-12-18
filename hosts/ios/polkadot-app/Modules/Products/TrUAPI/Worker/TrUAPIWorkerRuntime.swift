import Foundation
import FoundationExt
import IssueMonitoring
import Products
import TrUAPIHost

/// One product's worker, running headless behind a Worker execution.
///
/// Every modality shares one engine. The web view connects over the loopback
/// bridge. A QuickJS worker connects directly to its execution in Rust.
///
/// A stop can interrupt startup at any suspension, including a navigation
/// that never returns.
actor TrUAPIWorkerRuntime {
    enum Engine: Sendable {
        case webView(@Sendable () -> JSEngineProtocol)
        case quickJs(@Sendable () async throws -> Data)
    }

    private let productUrl: URL
    private let executionModel: RustRuntimeEnvironment.ExecutionModel
    private let engine: Engine
    private let logger: LoggerProtocol

    private var webView: JSEngineProtocol?
    private var engineMonitor: JSEngineMonitor?
    private var moduleBridge: JSESModuleBridge?
    private var disposed = false

    init(
        productUrl: URL,
        executionModel: RustRuntimeEnvironment.ExecutionModel,
        engine: Engine,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.productUrl = productUrl
        self.executionModel = executionModel
        self.engine = engine
        self.logger = logger
    }

    /// The callbacks belong to the web view. Rust reports QuickJS readiness and failures directly.
    func start(
        onEngineLost: @escaping @Sendable () -> Void,
        onModuleStarted: @Sendable () -> Void = {}
    ) async throws {
        try checkNotDisposed()

        logger.debug("Memory at product launch \(productUrl.logDescription): \(ProcessMemoryReader().read().logLine)")

        switch engine {
        case let .quickJs(load):
            let source = try await load()
            try checkNotDisposed()
            try executionModel.execution.startQuickJsWorker(entryUrl: productUrl.absoluteString, source: source)
        case let .webView(factory):
            try await startWebView(factory: factory, onEngineLost: onEngineLost)
            onModuleStarted()
        }
    }

    private func startWebView(
        factory: @Sendable () -> JSEngineProtocol,
        onEngineLost: @escaping @Sendable () -> Void
    ) async throws {
        let bootstrap = try executionModel.startBridge()
        let scripts = try RustRuntimeScriptsFactory(bootstrapScript: bootstrap).makeScripts()
        let jsEngine = factory()
        try await bootEngine(jsEngine, scripts: scripts, onEngineLost: onEngineLost)
        try checkNotDisposed()

        let bridge = JSESModuleBridge(engine: jsEngine)
        await bridge.install()
        try checkNotDisposed()
        moduleBridge = bridge

        try await bridge.executeScript(url: productUrl)
        try checkNotDisposed()

        logger.debug("[truapi] worker running: \(productUrl)")
    }

    func dispose() async {
        guard !disposed else { return }
        disposed = true

        engineMonitor?.stop()
        engineMonitor = nil

        let moduleBridge = moduleBridge
        self.moduleBridge = nil
        await moduleBridge?.dispose()

        let webView = webView
        self.webView = nil
        await webView?.destroy()

        executionModel.chainConnections.closeAll()

        logger.debug("[truapi] worker stopped: \(productUrl)")
    }

    /// The capability handler is installed before the page exists, so a script
    /// that asks for a camera on its first line is prompted rather than denied.
    private func bootEngine(
        _ jsEngine: JSEngineProtocol,
        scripts: [JSEngineScript],
        onEngineLost: @escaping @Sendable () -> Void
    ) async throws {
        webView = jsEngine
        await jsEngine.registerJSDeviceCapabilityHandler(
            executionModel.osPermissionAsker.makeDeviceCapabilityHandler(
                execution: executionModel.execution
            )
        )
        await jsEngine.onTermination(onEngineLost)
        try checkNotDisposed()
        try await jsEngine.initialize(with: scripts)
        let state = await jsEngine.getState()
        try checkNotDisposed()
        guard state == .ready else { throw ScriptExecutorError.engineInitFailed }

        let monitor = JSEngineMonitor(
            engine: jsEngine,
            pauseEvent: .willResignActive,
            resumeEvent: .didBecomeActive
        )
        monitor.start()
        engineMonitor = monitor
    }

    private func checkNotDisposed() throws {
        guard !disposed else { throw CancellationError() }
    }
}
