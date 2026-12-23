import Foundation
import os

/// Holds the payments of the Dashboard session that is attached to the Core, if any.
final class ProductPaymentsSlot: Sendable {
    /// One session's payments. Its identity tells whether that session is still the attached one.
    final class Attachment: @unchecked Sendable {
        let payments: any ProductPaymentServing

        init(payments: any ProductPaymentServing) {
            self.payments = payments
        }
    }

    private struct State {
        var current: Attachment?
        var observers: [UUID: AsyncStream<Attachment?>.Continuation] = [:]
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    var current: Attachment? {
        state.withLock { $0.current }
    }

    func attach(_ payments: any ProductPaymentServing) {
        replace(with: Attachment(payments: payments))
    }

    func detach() {
        replace(with: nil)
    }

    /// The current attachment first, then each change. A slow reader gets only the latest one.
    ///
    /// Not an `AsyncCurrentValueSubject`: that keeps a finished reader's buffer, which would hold
    /// the Coinage of every later session for as long as the Core lives.
    func changes() -> AsyncStream<Attachment?> {
        let (stream, continuation) = AsyncStream<Attachment?>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let observerId = UUID()

        continuation.onTermination = { [state] _ in
            state.withLock { $0.observers[observerId] = nil }
        }
        state.withLock { state in
            state.observers[observerId] = continuation
            continuation.yield(state.current)
        }

        return stream
    }
}

private extension ProductPaymentsSlot {
    func replace(with attachment: Attachment?) {
        state.withLock { state in
            state.current = attachment
            for observer in state.observers.values {
                observer.yield(attachment)
            }
        }
    }
}
