import Foundation
import Testing
import UIKit
@testable import GPURendering

/// Posts on an injected notification center, so the state changes the way the system changes it.
@MainActor
@Suite("System state")
struct GPUSystemStateTests {
    @Test func postedNotificationUpdatesTheValueAndCallsObservers() async {
        let center = NotificationCenter()
        var readings = GPUSystemReadings.quiet
        let state = GPUSystemState(center: center, readings: { readings })
        let (changes, continuation) = AsyncStream.makeStream(of: Void.self)
        let token = state.observe { continuation.yield() }

        readings.reduceMotion = true
        center.post(name: UIAccessibility.reduceMotionStatusDidChangeNotification, object: nil)

        var iterator = changes.makeAsyncIterator()
        _ = await iterator.next()

        #expect(state.reduceMotion)
        withExtendedLifetime(token) {}
    }

    @Test func releasedTokenIsNoLongerCalled() async {
        let center = NotificationCenter()
        let state = GPUSystemState(center: center, readings: { .quiet })
        var releasedCalls = 0
        let (changes, continuation) = AsyncStream.makeStream(of: Void.self)
        _ = state.observe { releasedCalls += 1 }
        let kept = state.observe { continuation.yield() }

        center.post(name: ProcessInfo.thermalStateDidChangeNotification, object: nil)

        var iterator = changes.makeAsyncIterator()
        _ = await iterator.next()

        #expect(releasedCalls == 0)
        withExtendedLifetime(kept) {}
    }

    @Test func policyInputsCarryTheStateAndTheGivenVisibility() {
        var readings = GPUSystemReadings.quiet
        readings.lowPower = true
        let state = GPUSystemState(center: NotificationCenter(), readings: { readings })

        let inputs = state.policyInputs(isVisible: false, budgetLevel: .halfRate)

        #expect(inputs == GPUFramePolicyInputs(
            isVisible: false,
            isAppActive: true,
            reduceMotion: false,
            lowPower: true,
            thermalState: .nominal,
            budgetLevel: .halfRate
        ))
    }
}

private extension GPUSystemReadings {
    static let quiet = GPUSystemReadings(
        isAppActive: true,
        reduceMotion: false,
        lowPower: false,
        thermalState: .nominal
    )
}
