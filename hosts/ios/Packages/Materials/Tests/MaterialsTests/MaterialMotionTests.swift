import CoreMotion
import Foundation
import simd
import Testing

@testable import Materials

/// The Material format reads the device's angles in its own convention. Android's values pin the mapping past
/// vertical, where CoreMotion's roll and pitch stop matching beta and gamma.
@Suite("Material motion")
struct MaterialMotionTests {
    @Test func anglesFollowTheDevicePastVertical() {
        let cos45: Float = 0.70710677
        let flat: [Float] = [1, 0, 0, 0, 1, 0, 0, 0, 1]
        let topRaised45: [Float] = [1, 0, 0, 0, cos45, -cos45, 0, cos45, cos45]
        let topRaised135: [Float] = [1, 0, 0, 0, -cos45, -cos45, 0, cos45, -cos45]
        let rightEdgeDown30: [Float] = [0.8660254, 0, 0.5, 0, 1, 0, -0.5, 0, 0.8660254]
        let quarterTurnLeft: [Float] = [0, -1, 0, 1, 0, 0, 0, 0, 1]
        let angles = [flat, topRaised45, topRaised135, rightEdgeDown30, quarterTurnLeft].map { rows in
            MaterialMotion(deviceToWorld: rows).orientation.rounded(.toNearestOrAwayFromZero)
        }
        #expect(angles == [[0, 0, 0], [0, 45, 0], [0, 135, 0], [0, 0, 30], [90, 0, 0]])
    }

    @Test func tiltIsGammaAndBetaOverNinetyAndRotationGoesColumnByColumn() {
        let rows: [Float] = [1, 0, 0, 0, 0.70710677, -0.70710677, 0, 0.70710677, 0.70710677]
        let motion = MaterialMotion(deviceToWorld: rows)
        #expect((motion.tilt * 100).rounded(.toNearestOrAwayFromZero) == [0, 50])
        let columns = simd_float3x3(
            SIMD3(1, 0, 0),
            SIMD3(0, 0.70710677, 0.70710677),
            SIMD3(0, -0.70710677, 0.70710677)
        )
        #expect(motion.rotation == columns)
    }

    @Test func coreMotionMatrixIsTransposedIntoDeviceToWorldRows() {
        var matrix = CMRotationMatrix()
        matrix.m12 = 2
        matrix.m21 = 3
        #expect(matrix.deviceToWorldRows == [0, 3, 0, 2, 0, 0, 0, 0, 0])
    }
}
