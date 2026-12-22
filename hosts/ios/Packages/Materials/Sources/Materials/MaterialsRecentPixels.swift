/// Keeps the pixels of the faces that left the screen last for a moment, so scrolling back to a card loads nothing.
@MainActor
final class MaterialsRecentPixels {
    static let shared = MaterialsRecentPixels(limit: 24)

    private struct Entry {
        let hold: MaterialsPixelHold
        let expiry: Task<Void, Never>
    }

    private let limit: Int
    private let lifetime: Duration
    private let clock: any Clock<Duration>
    /// Least recently shown first.
    private var entries: [Entry] = []

    init(limit: Int, lifetime: Duration = .seconds(5), clock: any Clock<Duration> = ContinuousClock()) {
        self.limit = limit
        self.lifetime = lifetime
        self.clock = clock
    }

    /// Takes over the hold of a node that left the screen. A face counts once, however many nodes it has.
    func keep(_ hold: MaterialsPixelHold) {
        forget(hold)
        let expiry = Task { [weak self, weak hold, clock, lifetime] in
            try? await clock.sleep(for: lifetime)
            guard !Task.isCancelled, let hold else { return }
            self?.forget(hold)
        }
        entries.append(Entry(hold: hold, expiry: expiry))
        guard entries.count > limit else { return }
        entries.removeFirst().expiry.cancel()
    }

    /// Lets go of the face `hold` holds, because it is on screen again or its time is up.
    func forget(_ hold: MaterialsPixelHold) {
        guard let index = entries.firstIndex(where: { $0.hold.faceID == hold.faceID }) else { return }
        entries.remove(at: index).expiry.cancel()
    }
}
