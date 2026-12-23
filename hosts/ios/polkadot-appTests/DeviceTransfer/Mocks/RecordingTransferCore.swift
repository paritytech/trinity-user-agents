@testable import polkadot_app
import Foundation
import TrUAPIHost

/// Records what a transfer asks of the core, without building one.
final class RecordingTransferCore: DeviceTransferCore, @unchecked Sendable {
    private let events: DeviceSyncTestEventRecorder<String>
    private let batches = DeviceSyncTestEventRecorder<CoreDeviceTransferBatch>()
    private let exported: Result<CoreDeviceTransferBatch, Error>
    private let applied: Result<Void, Error>

    var log: [String] { events.snapshot }
    var appliedBatches: [CoreDeviceTransferBatch] { batches.snapshot }

    init(
        events: DeviceSyncTestEventRecorder<String> = DeviceSyncTestEventRecorder(),
        exported: Result<CoreDeviceTransferBatch, Error> = .failure(DeviceTransferCoreError.released),
        applied: Result<Void, Error> = .success(())
    ) {
        self.events = events
        self.exported = exported
        self.applied = applied
    }

    func reportHandingOver() {
        events.record("handingOver")
    }

    func export(_: CoreDeviceTransferEntityKey) async throws -> CoreDeviceTransferBatch {
        events.record("export")
        return try exported.get()
    }

    func apply(_ batch: CoreDeviceTransferBatch) async throws {
        batches.record(batch)
        try applied.get()
    }

    func release() {
        events.record("release")
    }
}
