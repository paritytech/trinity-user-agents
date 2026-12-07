import UIKit

/// A copy of a Docklet settle that the render server plays over the layer's own transform. The settle's owner still
/// writes the transform on each frame. The copy only covers those writes, so the fold keeps moving on screen while
/// the main thread is busy.
extension CALayer {
    private static let dockletSettleCopyKey = "dockletSettleCopy"

    var isPlayingDockletSettleCopy: Bool {
        animation(forKey: Self.dockletSettleCopyKey) != nil
    }

    /// Plays `poses`, evenly spaced over `duration`, from the media time `start`. The copy holds its last pose until
    /// it is stopped, so a main thread that stays busy past the settle's end never shows an earlier pose.
    func playDockletSettleCopy(poses: [CGAffineTransform], duration: CFTimeInterval, from start: CFTimeInterval) {
        let copy = CAKeyframeAnimation(keyPath: "transform")
        copy.values = poses.map { NSValue(caTransform3D: CATransform3DMakeAffineTransform($0)) }
        copy.calculationMode = .linear
        copy.duration = duration
        copy.beginTime = convertTime(start, from: nil)
        copy.fillMode = .forwards
        copy.isRemovedOnCompletion = false
        add(copy, forKey: Self.dockletSettleCopyKey)
    }

    /// Removes the copy. Returns whether one was playing.
    func stopDockletSettleCopy() -> Bool {
        guard isPlayingDockletSettleCopy else {
            return false
        }
        removeAnimation(forKey: Self.dockletSettleCopyKey)
        return true
    }
}
