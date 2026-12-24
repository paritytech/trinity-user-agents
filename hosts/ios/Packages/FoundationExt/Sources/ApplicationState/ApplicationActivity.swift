import UIKit

@MainActor
public protocol ApplicationActivityProviding: Sendable {
    var isInBackground: Bool { get }

    func stream(for event: ApplicationStateStreamFactory.Event) -> AsyncStream<Void>

    /// Cancelling the caller ends the wait.
    func waitUntilInForeground() async
}

public extension ApplicationActivityProviding {
    func waitUntilInForeground() async {
        // Subscribed before the check, so a transition between the two can't be missed.
        let foregroundEvents = stream(for: .willEnterForeground)

        guard isInBackground else { return }

        for await _ in foregroundEvents {
            return
        }
    }
}

@MainActor
public final class ApplicationActivity {
    private let streamFactory: ApplicationStateStreamFactory

    public nonisolated init(streamFactory: ApplicationStateStreamFactory = ApplicationStateStreamFactory()) {
        self.streamFactory = streamFactory
    }
}

extension ApplicationActivity: ApplicationActivityProviding {
    public var isInBackground: Bool {
        UIApplication.shared.applicationState == .background
    }

    public func stream(for event: ApplicationStateStreamFactory.Event) -> AsyncStream<Void> {
        streamFactory.stream(for: event)
    }
}
