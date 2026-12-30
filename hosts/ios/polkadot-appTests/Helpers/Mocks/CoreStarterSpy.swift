@testable import polkadot_app

@MainActor
final class CoreStarterSpy: CoreStarting {
    private(set) var startCount = 0

    nonisolated init() {}

    func startCore() {
        startCount += 1
    }
}
