import struct TrUAPIHost.ProductId
import AsyncExtensions
import Foundation
import SubstrateSdk

/// Streams post-submission transfer lifecycle updates to the UI.
///
/// Contract: ``makeStream()`` always terminates after the last meaningful state.
/// A graceful finish whose last status is not `.failed` means the transfer succeeded.
/// Tracking must not delay or fail the submission path.
protocol TransferLifecycleReporting: Sendable {
    func makeStream() -> AnyAsyncSequence<OutgoingTransferState>
    func start(productId: ProductId?, paymentId: String, amountInPlanks: Balance)
}

/// Used for flows without post-submission tracking: success is reported
/// as soon as submission completes because the stream finishes immediately.
struct NoOpTransferLifecycleReporter: TransferLifecycleReporting {
    func makeStream() -> AnyAsyncSequence<OutgoingTransferState> {
        AsyncStream<OutgoingTransferState> { $0.finish() }.eraseToAnyAsyncSequence()
    }

    func start(productId _: ProductId?, paymentId _: String, amountInPlanks _: Balance) {}
}

/// Surfaced by the presenter when the lifecycle stream ends in a failed state.
enum TransferLifecycleError: Error {
    case transferFailed
}
