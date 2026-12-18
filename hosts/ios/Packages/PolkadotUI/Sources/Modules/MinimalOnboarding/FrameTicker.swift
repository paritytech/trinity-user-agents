import UIKit

/// Calls `tick` with each frame's time until it returns false.
@MainActor
final class FrameTicker: NSObject {
    private let tick: (CFTimeInterval) -> Bool
    private var link: CADisplayLink?

    init(tick: @escaping (CFTimeInterval) -> Bool) {
        self.tick = tick
    }

    func start() {
        let link = CADisplayLink(target: self, selector: #selector(step))
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func stop() {
        link?.invalidate()
        link = nil
    }

    @objc private func step(_ link: CADisplayLink) {
        if !tick(link.targetTimestamp) {
            stop()
        }
    }
}
