@testable import polkadot_app

struct FixedInstallationStatusStore: InstallationStatusStoring {
    let status: SavedInstallationStatus?

    func save(_: InstallationStatus) {}
}
