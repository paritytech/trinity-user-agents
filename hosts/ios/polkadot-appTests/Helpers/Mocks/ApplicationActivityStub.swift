import Foundation
import FoundationExt
import StructuredConcurrencyTestSupport

@MainActor
final class ApplicationActivityStub: ApplicationActivityProviding {
    private(set) var isInBackground: Bool
    private(set) var waitCallCount = 0
    private(set) var cancelledWaitCount = 0

    let changes = StateChangeSignal()

    private let gate = TestGate()
    private var eventContinuations: [ApplicationStateStreamFactory.Event: [AsyncStream<Void>.Continuation]] = [:]

    init(isInBackground: Bool = false) {
        self.isInBackground = isInBackground
    }

    func stream(for event: ApplicationStateStreamFactory.Event) -> AsyncStream<Void> {
        let (events, continuation) = AsyncStream<Void>.makeStream()
        eventContinuations[event, default: []].append(continuation)

        return events
    }

    func waitUntilInForeground() async {
        guard isInBackground else { return }

        waitCallCount += 1
        changes.signal()

        do {
            try await gate.pass()
        } catch {
            cancelledWaitCount += 1
            changes.signal()
        }
    }

    func enterForeground() {
        isInBackground = false

        gate.open()
        gate.release()
        eventContinuations[.willEnterForeground]?.forEach { $0.yield() }
    }
}
