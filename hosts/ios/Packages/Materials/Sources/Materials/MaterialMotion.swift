import CoreMotion
import Foundation
import simd

/// How the phone is held, as the Material format's device angles in degrees.
struct MaterialMotion: Equatable {
    /// `(gamma / 90, beta / 90)`.
    let tilt: SIMD2<Float>
    /// `(alpha, beta, gamma)`.
    let orientation: SIMD3<Float>
    /// Column after column.
    let rotation: [Float]

    static let still = MaterialMotion(tilt: .zero, orientation: .zero, rotation: [1, 0, 0, 0, 1, 0, 0, 0, 1])
}

extension MaterialMotion {
    /// The angles of a device-to-world rotation given row after row, `Rz(alpha) Rx(beta) Ry(gamma)`.
    /// Beta runs the whole turn, from -180 to 180, and alpha from 0 to 360. Gamma stays within 90
    /// degrees, so the sign of the last entry, `cos(beta) cos(gamma)`, says on which side of
    /// vertical beta lies. The same reading as the Android host.
    init(deviceToWorld rows: [Float]) {
        let upright = rows[8] >= 0
        let sign: Float = upright ? 1 : -1
        let pitch = asin(min(max(rows[7], -1), 1)).degrees
        let alpha = atan2(-sign * rows[1], sign * rows[4]).degrees.wrapped(from: 0)
        let beta = (upright ? pitch : 180 - pitch).wrapped(from: -180)
        let gamma = atan2(-sign * rows[6], sign * rows[8]).degrees
        self.init(
            tilt: SIMD2(gamma / 90, beta / 90),
            orientation: SIMD3(alpha, beta, gamma),
            rotation: (0 ..< 9).map { rows[($0 % 3) * 3 + $0 / 3] }
        )
    }
}

private extension Float {
    var degrees: Float { self * 180 / .pi }

    func wrapped(from start: Float) -> Float {
        let turns = (self - start).truncatingRemainder(dividingBy: 360)
        return (turns < 0 ? turns + 360 : turns) + start
    }
}

extension CMRotationMatrix {
    /// Core Motion's matrix turns the reference frame into the device's, so its columns are the
    /// rows of the device-to-world rotation.
    var deviceToWorldRows: [Float] { [m11, m21, m31, m12, m22, m32, m13, m23, m33].map(Float.init) }
}
