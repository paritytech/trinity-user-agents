import Foundation
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// One headless worker runtime serves every modality, so a worker script is
/// given the same engine whichever surface asked for it.
struct TrUAPIWorkerRuntimeTests {
    @Test
    func quickJsLeavesReadinessToTheCoreAndOpensNoWebViewBridge() async throws {
        let source = Data("await Promise.resolve()".utf8)
        let url = URL(string: "https://product.invalid/worker.js")!
        let execution = MockProductExecution()
        let connections = MockChainConnections()
        let runtime = TrUAPIWorkerRuntime(
            productUrl: url,
            executionModel: makeExecutionModel(execution: execution, chainConnections: connections),
            engine: .quickJs { source }
        )

        try await runtime.start(
            onEngineLost: { Issue.record("QuickJS has no web process") },
            onModuleStarted: { Issue.record("The entry may still be awaiting a promise") }
        )

        #expect(execution.quickJsModule?.url == url.absoluteString)
        #expect(execution.quickJsModule?.source == source)
        #expect(execution.startWsBridgeCallCount == 0)
        await runtime.dispose()
        #expect(connections.closeAllCallCount == 1)
    }

    /// The handler is what turns a `getUserMedia` call into the host's own
    /// permission prompt. Without it the engine denies the request outright, so
    /// the same worker script would be prompted under chat and refused here.
    @Test
    func letsTheWorkerAskForTheDeviceCapabilitiesItDeclares() async throws {
        let engine = MockJSEngine()
        let runtime = makeRuntime(engine: engine)

        try await runtime.start {}

        #expect(engine.mediaHandlerWasInstalledAtInitialization)

        await runtime.dispose()
    }

    @Test
    func logsMemoryAtLaunchWhenTheEngineFailsToBoot() async {
        // Given
        let logger = RecordingLogger()
        let engine = MockJSEngine()
        engine.onInitialize = { throw ScriptExecutorError.engineInitFailed }
        let runtime = makeRuntime(engine: engine, logger: logger)

        // When
        await #expect(throws: ScriptExecutorError.self) {
            try await runtime.start {}
        }

        // Then
        let launchLines = logger.lines.filter {
            $0.level == .debug &&
                $0.message.hasPrefix("Memory at product launch https://product.invalid/worker.js: process=")
        }
        #expect(launchLines.count == 1)

        await runtime.dispose()
    }

    /// The bootstrap carries the loopback port and token, so it has to be in
    /// place before the page exists rather than evaluated into a live page.
    @Test
    func installsTheBootstrapBeforeTheProductLoads() async throws {
        let engine = MockJSEngine()
        let execution = MockProductExecution()
        let runtime = makeRuntime(engine: engine, execution: execution)

        try await runtime.start {}

        #expect(execution.startWsBridgeCallCount == 1)
        #expect(execution.permissionRequests.isEmpty)

        #expect(engine.initializedScripts.count == 2)
        #expect(engine.initializedScripts[0]
            .content == #"window.__truapi_localhost = { url: "ws://127.0.0.1:0/?t=test" };"#)
        #expect(engine.initializedScripts[0].insertionPoint == .atDocStart)
        #expect(engine.initializedScripts[1].content.contains("freezeAndDelete"))
        #expect(engine.initializedScripts[1].insertionPoint == .atDocStart)
        #expect(!engine.evaluatedScripts.contains { $0.contains("__truapi_localhost") })
        #expect(!engine.evaluatedScripts.contains { $0.contains("freezeAndDelete") })

        await runtime.dispose()
    }

    /// A stop landing mid-boot must not leave the product's script running: the
    /// engine goes before any product code is evaluated.
    @Test
    func destroysTheEngineBeforeProductCodeWhenDisposedMidBoot() async throws {
        let engine = MockJSEngine()
        let execution = MockProductExecution()
        let runtime = makeRuntime(engine: engine, execution: execution)
        engine.onInitialize = { [weak engine] in
            await runtime.dispose()
            #expect(engine?.destroyCallCount == 1)
        }

        await #expect(throws: CancellationError.self) {
            try await runtime.start {}
        }

        #expect(engine.destroyCallCount == 1)
        #expect(engine.evaluatedScripts.isEmpty)
        #expect(execution.closeCallCount == 0)
        #expect(execution.stopWsBridgeCallCount == 0)
    }

    @Test
    func aWebViewCannotStartAfterItsLaunchWasStopped() async {
        let engine = WKWebViewJSEngine(
            engineBaseUrl: URL(fileURLWithPath: "/"),
            scriptHandlers: [],
            hostWindowProvider: { nil },
            logger: MockLogger()
        )
        await engine.destroy()

        await #expect(throws: CancellationError.self) {
            try await engine.initialize(with: [])
        }
        #expect(await engine.getState() == .destroyed)
    }

    @Test
    func disposesItsWebViewAndChainPoolOnceWithoutClosingTheCoreExecution() async throws {
        let engine = MockJSEngine()
        let execution = MockProductExecution()
        let chainConnections = MockChainConnections()
        let runtime = makeRuntime(
            engine: engine,
            execution: execution,
            chainConnections: chainConnections
        )

        try await runtime.start {}
        await runtime.dispose()
        await runtime.dispose()

        #expect(engine.destroyCallCount == 1)
        #expect(execution.stopWsBridgeCallCount == 0)
        #expect(execution.closeCallCount == 0)
        #expect(chainConnections.closeAllCallCount == 1)
    }
}

private func makeRuntime(
    engine: JSEngineProtocol,
    execution: MockProductExecution = MockProductExecution(),
    chainConnections: MockChainConnections = MockChainConnections(),
    logger: LoggerProtocol = Logger.shared
) -> TrUAPIWorkerRuntime {
    TrUAPIWorkerRuntime(
        productUrl: URL(string: "https://product.invalid/worker.js")!,
        executionModel: RustRuntimeEnvironment.ExecutionModel(
            execution: execution,
            chainConnections: chainConnections,
            osPermissionAsker: OSPermissionAsker()
        ),
        engine: .webView { engine },
        logger: logger
    )
}
