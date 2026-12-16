import CoreGraphics
import Foundation
import Testing
@testable import polkadot_app

@Suite("DockletGlide")
struct DockletGlideTests {
    private let glide = DockletGlide(start: 10, rest: .tucked, startProgress: 0)

    private func progress(atShare share: Double) -> CGFloat {
        glide.progress(at: glide.start + share * DockletGlide.duration)
    }

    @Test("The glide leaves from where the bar was and lands on its rest at its full length, not before")
    func glideRunsItsLength() {
        #expect(abs(progress(atShare: 0)) < 1e-4)
        #expect(!glide.hasLanded(at: glide.start + DockletGlide.duration - 0.01))
        #expect(glide.hasLanded(at: glide.start + DockletGlide.duration))
        #expect(abs(progress(atShare: 1) - 1) < 1e-4)
    }

    @Test("The glide gathers speed from rest, so the user sees the bar start to move")
    func glideEasesIn() {
        #expect(progress(atShare: 0.1) < 0.05)
    }

    @Test("The glide slows into its rest, so the bar settles at the edge instead of stopping hard")
    func glideSettlesIntoRest() {
        let lastStep = progress(atShare: 1) - progress(atShare: 0.9)
        let middleStep = progress(atShare: 0.45) - progress(atShare: 0.35)
        #expect(progress(atShare: 0.9) > 0.97)
        #expect(lastStep < middleStep / 10)
    }

    @Test("A glide from part way moves only the distance that is left")
    func glideFromPartWay() {
        let partWay = DockletGlide(start: 0, rest: .tucked, startProgress: 0.5)
        #expect(abs(partWay.progress(at: 0) - 0.5) < 1e-4)
        #expect(abs(partWay.progress(at: DockletGlide.duration) - 1) < 1e-4)
    }

    @Test("The glide only moves toward its rest")
    func glideRisesTheWholeWay() {
        let progresses = (0 ... 60).map { progress(atShare: Double($0) / 60) }
        #expect(zip(progresses, progresses.dropFirst()).allSatisfy { $0 <= $1 })
    }
}
