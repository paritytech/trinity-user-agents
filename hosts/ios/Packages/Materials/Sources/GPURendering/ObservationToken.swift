import Foundation

/// Keeps an observation open for as long as it is held. Releasing it ends the observation.
public final class ObservationToken {
    private let cancel: () -> Void

    init(cancel: @escaping () -> Void) {
        self.cancel = cancel
    }

    deinit {
        cancel()
    }
}
