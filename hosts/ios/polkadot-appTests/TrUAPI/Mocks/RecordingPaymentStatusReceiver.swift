import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import TrUAPIHost
@testable import polkadot_app

/// The core as the payments bridge sees it: keeps every status it is told, in order.
final class RecordingPaymentStatusReceiver: ProductPaymentStatusReceiving, Sendable {
    enum Report: Equatable, Sendable {
        case topUp(HostPaymentTopUpStatusSubscribeItem)
        case payment(HostPaymentStatusSubscribeItem)
        case balance(String)
    }

    private let reports = AsyncStream<Report>.makeStream()

    /// The oldest report not returned yet, waiting for it if needed.
    func nextReport() async throws -> Report? {
        try await withTimeout(.hangGuard) { [stream = reports.stream] in
            await stream.first { _ in true }
        }
    }

    func notifyTopUpStatus(productId _: ProductId, id _: Data, status: HostPaymentTopUpStatusSubscribeItem) throws {
        reports.continuation.yield(.topUp(status))
    }

    func notifyPaymentStatus(productId _: ProductId, id _: Data, status: HostPaymentStatusSubscribeItem) throws {
        reports.continuation.yield(.payment(status))
    }

    func notifyBalance(available: String) {
        reports.continuation.yield(.balance(available))
    }
}
