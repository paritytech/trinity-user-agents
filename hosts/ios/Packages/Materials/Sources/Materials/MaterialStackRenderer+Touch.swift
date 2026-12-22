import Foundation
import GPURendering
import Metal
import QuartzCore
import TrUAPIHost

struct UploadedTrail {
    let area: ObjectIdentifier
    let revision: UInt64
    let texture: MTLTexture
}

extension MaterialStackRenderer {
    /// What outlives a renderer whose pixels were released: `Elapsed` keeps counting off screen, and a node that was
    /// slow stays at the budget step it reached.
    struct Continuation {
        var elapsedOrigin: CFTimeInterval?
        let budget: GPUBudgetTracker
    }

    var continuation: Continuation {
        Continuation(elapsedOrigin: elapsedOrigin, budget: budget)
    }

    func resume(_ continuation: Continuation) {
        elapsedOrigin = continuation.elapsedOrigin
        budget = continuation.budget
    }

    /// Starts `Elapsed` again at the next frame, for a new tree that keeps these layers.
    func restartElapsed() {
        elapsedOrigin = nil
    }

    /// Seconds since the first frame after the renderer was made or restarted, `now` on the `CACurrentMediaTime`
    /// clock.
    func elapsed(at now: CFTimeInterval) -> Float {
        let origin = elapsedOrigin ?? now
        elapsedOrigin = origin
        return Float(now - origin)
    }

    func frameInputs(frame: GPUFrame, target: MTLTexture) -> MaterialFrameInputs {
        var inputs = MaterialFrameInputs(frame: frame, target: target)
        let now = CACurrentMediaTime()
        if let touchInputs = touch?.inputs(nowSeconds: now) {
            inputs.touch = SIMD4(touchInputs.touch.padded(to: 4))
            inputs.touchState = SIMD2(touchInputs.state.padded(to: 2))
            inputs.replay = touchInputs.replay
        }
        inputs.elapsed = elapsed(at: now)
        if frame.timeFrozen {
            inputs.elapsed = Self.reducedMotionElapsed
            inputs.replay = Self.reducedMotionElapsed
        }
        return inputs
    }

    /// The trail of the enclosing Touch node, uploaded again only when the area or its revision moved. A new revision
    /// of the same size replaces the bytes in place.
    func trailTexture(context: GPUContextProtocol) -> MTLTexture? {
        guard readsTrail, let touch, let image = touch.trail() else { return nil }
        let area = ObjectIdentifier(touch)
        if let trail, trail.area == area, trail.revision == image.revision { return trail.texture }
        let width = Int(image.width)
        let height = Int(image.height)
        let bytes = Data(image.bytes)
        if let trail, trail.texture.width == width, trail.texture.height == height, bytes.count == width * height {
            bytes.withUnsafeBytes { buffer in
                guard let start = buffer.baseAddress else { return }
                trail.texture.replace(
                    region: MTLRegionMake2D(0, 0, width, height),
                    mipmapLevel: 0,
                    withBytes: start,
                    bytesPerRow: width
                )
            }
            self.trail = UploadedTrail(area: area, revision: image.revision, texture: trail.texture)
            return trail.texture
        }
        guard let texture = try? context.texture(r8: bytes, width: width, height: height) else { return nil }
        trail = UploadedTrail(area: area, revision: image.revision, texture: texture)
        return texture
    }
}

private extension [Float] {
    func padded(to count: Int) -> [Float] {
        Array(prefix(count)) + [Float](repeating: 0, count: Swift.max(0, count - self.count))
    }
}
