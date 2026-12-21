import Foundation
import FoundationExt
import IssueMonitoring
import Products
import TrUAPIHost

/// One product's worker, running headless behind a Worker execution.
///
/// The script runs in a web view with no screen of its own: the bootstrap
/// publishes the execution's loopback bridge before the page exists, the entry
/// module connects to it, and everything the worker draws comes back over the
/// execution rather than through any view. Every modality is served from this
/// one runtime, so a worker script is given the same engine whichever surface
/// asked for it.
///
/// A stop can interrupt startup at any suspension, including a navigation
/// that never returns.
actor WebViewWorkerRuntime {
    private let productUrl: URL
    private let executionModel: RustRuntimeEnvironment.ExecutionModel
    private let engineFactory: @Sendable () -> JSEngineProtocol
    private let logger: LoggerProtocol

    private var engine: JSEngineProtocol?
    private var engineMonitor: JSEngineMonitor?
    private var moduleBridge: JSESModuleBridge?
    private var disposed = false

    init(
        productUrl: URL,
        executionModel: RustRuntimeEnvironment.ExecutionModel,
        engineFactory: @escaping @Sendable () -> JSEngineProtocol,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.productUrl = productUrl
        self.executionModel = executionModel
        self.engineFactory = engineFactory
        self.logger = logger
    }

    /// `onEngineLost` runs if the engine dies once it is up. For example,
    /// iOS might kill engine once the app goes background.
    func start(onEngineLost: @escaping @Sendable () -> Void) async throws {
        try checkNotDisposed()

        logger.debug("Memory at product launch \(productUrl.logDescription): \(ProcessMemoryReader().read().logLine)")

        let bootstrap = try executionModel.startBridge()
        let scripts = try RustRuntimeScriptsFactory(bootstrapScript: bootstrap).makeScripts()
        let jsEngine = try await bootEngine(scripts: scripts, onEngineLost: onEngineLost)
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

        let engine = engine
        self.engine = nil
        await engine?.destroy()

        executionModel.chainConnections.closeAll()

        logger.debug("[truapi] worker stopped: \(productUrl)")
    }

    /// The capability handler is installed before the page exists, so a script
    /// that asks for a camera on its first line is prompted rather than denied.
    private func bootEngine(
        scripts: [JSEngineScript],
        onEngineLost: @escaping @Sendable () -> Void
    ) async throws -> JSEngineProtocol {
        let jsEngine = engineFactory()
        engine = jsEngine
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

        return jsEngine
    }

    private func checkNotDisposed() throws {
        guard !disposed else { throw CancellationError() }
    }
}

extension WebViewWorkerRuntime: TrUAPIWorkerRunning {
    func start(attempt: WorkerAttempt) async throws {
        try await start { _ = attempt.failed(reason: "WebView process terminated") }
        _ = attempt.moduleStarted()
    }
}
