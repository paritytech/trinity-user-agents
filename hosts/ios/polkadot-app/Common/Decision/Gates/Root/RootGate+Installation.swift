import Foundation

extension RootGate {
    /// Only an installation saved as active reaches the dashboard, so an inactive phone never starts chat or coinage.
    struct Installation: DecisionGate {
        private let statusStore: InstallationStatusStoring

        init(statusStore: InstallationStatusStoring) {
            self.statusStore = statusStore
        }

        func evaluate() -> RootDestination? {
            #if E2E_TEST
                // UI automation restores one shared test account on a fresh simulator every run, so an earlier
                // run's record always names another installation and this gate would block every flow.
                return nil
            #else
                return destination
            #endif
        }

        private var destination: RootDestination? {
            switch statusStore.status {
            case .active:
                nil
            case .inactive,
                 .unreadable:
                .deviceTransfer
            case nil:
                .installationCheck
            }
        }
    }
}
