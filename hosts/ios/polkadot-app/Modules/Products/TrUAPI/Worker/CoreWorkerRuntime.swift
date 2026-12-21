import Foundation
import IssueMonitoring
import Products
import TrUAPIHost

/// A worker's files on disk: the folder its modules load from and the entry module in it.
struct ProductWorkerScript: Equatable {
    let folder: URL
    let entry: String
}

/// One product's worker, running as a script inside the core behind a Worker execution.
///
/// The core evaluates the entry module, serves the script's frames and reports the
/// module start and any failure on the attempt itself, so this only starts the script
/// and stops it.
actor CoreWorkerRuntime: TrUAPIWorkerRunning {
    private let script: ProductWorkerScript
    private let executionModel: RustRuntimeEnvironment.ExecutionModel
    private let logger: LoggerProtocol

    private var launch: (any WorkerLaunch)?
    private var disposed = false

    init(
        script: ProductWorkerScript,
        executionModel: RustRuntimeEnvironment.ExecutionModel,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.script = script
        self.executionModel = executionModel
        self.logger = logger
    }

    func start(attempt _: WorkerAttempt) throws {
        guard !disposed else { throw CancellationError() }

        logger.debug("Memory at product launch \(script.entry): \(ProcessMemoryReader().read().logLine)")

        launch = executionModel.execution.runProductWorker(folder: script.folder.path, entry: script.entry)
    }

    func dispose() {
        guard !disposed else { return }
        disposed = true

        launch?.stop()
        launch = nil

        executionModel.chainConnections.closeAll()

        logger.debug("[truapi] script worker stopped: \(script.entry)")
    }
}
