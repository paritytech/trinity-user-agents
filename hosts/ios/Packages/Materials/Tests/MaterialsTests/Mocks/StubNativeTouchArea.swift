import CoreGraphics
import Foundation
import TrUAPIHost

/// Records the finger samples it takes, fires `actions` for each, and answers whatever touch and trail a test sets.
final class StubNativeTouchArea: NativeTouchAreaProtocol, @unchecked Sendable {
    struct Sample: Equatable {
        let phase: TouchPhase
        let point: CGPoint
        let seconds: Double
    }

    var actions: [String] = []
    var touch: [Float] = [0, 0, 0, 0]
    var trailImage: TrailImage?
    var replay: Float = 0
    private(set) var samples: [Sample] = []

    func touch(phase: TouchPhase, x: Double, y: Double, atSeconds: Double) -> [String] {
        samples.append(Sample(phase: phase, point: CGPoint(x: x, y: y), seconds: atSeconds))
        return actions
    }

    func inputs(nowSeconds _: Double) -> TouchInputs {
        TouchInputs(touch: touch, state: [0, -1], replay: replay)
    }

    func trail() -> TrailImage? {
        trailImage
    }
}
