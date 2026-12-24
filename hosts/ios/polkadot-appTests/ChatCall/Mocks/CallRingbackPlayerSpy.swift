@testable import polkadot_app

@MainActor
final class CallRingbackPlayerSpy: CallRingbackPlaying {
    private(set) var playCount = 0
    private(set) var stopCount = 0

    func play() {
        playCount += 1
    }

    func stop() {
        stopCount += 1
    }
}
