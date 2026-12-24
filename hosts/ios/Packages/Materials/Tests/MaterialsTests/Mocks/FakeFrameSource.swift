@testable import Materials

@MainActor
final class FakeFrameSource: MaterialsBaseFrameSource {
    var onFrame: (@MainActor () -> Void)?
    var isRunning = false

    func tick() {
        onFrame?()
    }

    /// Ticks the frames a request waits before its Base is taken, so the request runs on the last of them.
    func tickPastWait() {
        tick()
        tick()
    }
}
