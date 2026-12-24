import Foundation
import StructuredConcurrency
import IssueMonitoring

enum DeviceTransferProgress: Equatable {
    /// `total` counts only the first round, so `applied` can pass it.
    case syncing(applied: Int, total: Int)
    case files(DeviceTransferFileProgress)
}

struct DeviceTransferReceiverSettings {
    var connectTimeout: Duration = .seconds(45)
    var responseTimeout: Duration = .seconds(60)
    var clock: any Clock<Duration> = ContinuousClock()
}

struct DeviceTransferReceiverDependencies {
    let updateApplier: DeviceSyncIncomingUpdateApplier
    let coinageStateApplier: DeviceSyncCoinageStateApplying
    let checkpointStore: DeviceTransferCheckpointStoring
    let retryStrategy: any DeviceTransferRetryUpdateStrategyProtocol
    let deviceKeyManager: DeviceEncryptionKeyManaging
    let filePuller: DeviceTransferFilePulling
    let claimsDroppedDiagnostic: IssueDiagnostic
    let logger: LoggerProtocol
    var dataFailureDiagnostic: IssueDiagnostic = NoopIssueDiagnostic()
}

final class DeviceTransferReceiverClient: DeviceTransferClientProtocol {
    private let flow: any DevicePeerConnectionFlowing
    private let senderInstallationId: Data
    private let dependencies: DeviceTransferReceiverDependencies
    private let settings: DeviceTransferReceiverSettings

    init(
        flow: any DevicePeerConnectionFlowing,
        senderInstallationId: Data,
        dependencies: DeviceTransferReceiverDependencies,
        settings: DeviceTransferReceiverSettings = DeviceTransferReceiverSettings()
    ) {
        self.flow = flow
        self.senderInstallationId = senderInstallationId
        self.dependencies = dependencies
        self.settings = settings
    }

    func run(onEvent: @escaping DeviceTransferRunEventHandler) async throws {
        let events = await DeviceTransferEventStream.open(
            flow: flow,
            timeout: settings.responseTimeout,
            clock: settings.clock
        )

        do {
            try await flow.abortOnLocalFailure(reportingTo: dependencies.dataFailureDiagnostic, as: "receiver") {
                try await transfer(with: events, onEvent: onEvent)
            }
            await events.close()
        } catch {
            await events.close()
            throw error
        }
    }
}

private extension DeviceTransferReceiverClient {
    func transfer(
        with events: DeviceTransferEventStream,
        onEvent: @escaping DeviceTransferRunEventHandler
    ) async throws {
        let flow = flow
        try await withTimeout(settings.connectTimeout) { try await flow.start() }

        let checkpoint = dependencies.checkpointStore.checkpoint(for: senderInstallationId)
        try await flow.sendTransferControl(.resume(fromTimePoint: checkpoint))

        var session = DeviceTransferReceiverSession(
            senderInstallationId: senderInstallationId,
            dependencies: dependencies,
            onProgress: { onEvent(.progress($0)) }
        )

        while try await !session.handle(events.next()) {}

        try await DeviceTransferLocalFailureHandler.withLocalFailure {
            try await dependencies.filePuller.pullMissingFiles { onEvent(.progress(.files($0))) }
        }
        try await flow.sendTransferControl(.receiverCompleted)
    }
}

private struct DeviceTransferReceiverSession {
    let senderInstallationId: Data
    let dependencies: DeviceTransferReceiverDependencies
    let onProgress: @Sendable (DeviceTransferProgress) -> Void

    private var total: Int?
    private var applied = 0
    /// Updates and controls are separate streams, so an update can overtake `senderStarted`.
    private var earlyUpdates: [Chat.DeviceSyncUpdate] = []
    private var waitingStates: [Chat.DeviceSyncCoinageMessageStatusUpdate] = []

    init(
        senderInstallationId: Data,
        dependencies: DeviceTransferReceiverDependencies,
        onProgress: @escaping @Sendable (DeviceTransferProgress) -> Void
    ) {
        self.senderInstallationId = senderInstallationId
        self.dependencies = dependencies
        self.onProgress = onProgress
    }

    /// Returns `true` once the sender has completed.
    mutating func handle(_ event: DeviceTransferEvent) async throws -> Bool {
        switch event {
        case let .control(.senderStarted(deviceEncryptionKey, totalChanges)):
            try await DeviceTransferLocalFailureHandler.withLocalFailure {
                try dependencies.deviceKeyManager.importPrivateKey(deviceEncryptionKey)
            }
            total = Int(totalChanges)
            applied = 0
            reportProgress()
            try await applyEarlyUpdates()
        case .control(.senderCompleted):
            dropWaitingStates()
            return true
        case let .update(update):
            if total == nil {
                earlyUpdates.append(update)
            } else {
                try await apply(update)
            }
        case .control,
             .ack:
            break
        }

        return false
    }
}

private extension DeviceTransferReceiverSession {
    mutating func applyEarlyUpdates() async throws {
        let updates = earlyUpdates
        earlyUpdates = []

        for update in updates {
            try await apply(update)
        }
    }

    mutating func apply(_ update: Chat.DeviceSyncUpdate) async throws {
        guard !update.entities.isEmpty else {
            try await closeRound(at: update)
            return
        }

        waitingStates += try await applyUpdate(update)
        applied += update.entities.reduce(0) { $0 + $1.itemCount }
        reportProgress()
        saveCheckpointIfAdvanced(update.timePoint)
    }

    /// All of a round's messages precede its closing update, so waiting transfer states are retried here.
    mutating func closeRound(at update: Chat.DeviceSyncUpdate) async throws {
        if !waitingStates.isEmpty {
            let states = waitingStates
            waitingStates = try await DeviceTransferLocalFailureHandler.withLocalFailure {
                try await dependencies.coinageStateApplier.applyTransferStates(states)
            }
        }

        try await applyUpdate(update)

        guard waitingStates.isEmpty else {
            dependencies.logger
                .warning("Device transfer checkpoint held back by \(waitingStates.count) transfer state(s)")
            return
        }

        saveCheckpointIfAdvanced(update.timePoint)
    }

    /// A rethrown failure drops the connection, and the reconnect resends from the checkpoint, which is saved only
    /// after a successful apply. A checkpoint the strategy gives up on aborts both phones.
    @discardableResult
    func applyUpdate(_ update: Chat.DeviceSyncUpdate) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        do {
            return try await dependencies.updateApplier.apply(update)
        } catch let error as DeviceSyncApplyError {
            guard dependencies.retryStrategy.shouldRetry(failedUpdateAt: storedCheckpoint) else {
                throw DeviceTransferLocalFailure(underlying: error)
            }
            throw error
        }
    }

    var storedCheckpoint: UInt64 {
        dependencies.checkpointStore.checkpoint(for: senderInstallationId) ?? 0
    }

    /// A stamp marks every earlier page as applied, so it only moves forward, and never past a claim still
    /// waiting for its message.
    func saveCheckpointIfAdvanced(_ timePoint: UInt64) {
        guard waitingStates.isEmpty else { return }

        let stored = storedCheckpoint
        guard timePoint > 0, timePoint >= stored else { return }

        dependencies.checkpointStore.save(timePoint, senderInstallationId: senderInstallationId)
    }

    mutating func dropWaitingStates() {
        guard !waitingStates.isEmpty else { return }

        dependencies.logger
            .warning("Device transfer dropped \(waitingStates.count) transfer state(s) without a message")
        dependencies.claimsDroppedDiagnostic.recordFailure(
            for: "claims",
            error: nil,
            counters: ["claims": waitingStates.count]
        )
        waitingStates = []
    }

    func reportProgress() {
        guard let total else { return }
        onProgress(.syncing(applied: applied, total: total))
    }
}
