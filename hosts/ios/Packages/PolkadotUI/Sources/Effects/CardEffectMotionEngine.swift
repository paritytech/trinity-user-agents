import CoreMotion
import GPURendering
import SwiftUI

// Shared gyroscope source for the card effects. Gravity comes from
// `MotionInput`, the app's single `CMMotionManager` (Apple advises one
// per app, and the coins' lighting reads the same one), ref-counted across
// every `.motionFillingShader` and `.motionShine` in use. Tilt is normalised to
// -1...1, relative to a reference captured after a short warmup so neutral
// locks onto the user's hold.
// `delayedTilt` is a lagged copy used by trailing layers (e.g. a wordmark).
// The frame policy stops the motion while Reduce Motion is on, and applies one
// reading per frame interval when the policy caps the frame rate.

@MainActor
@Observable
final class CardEffectMotionEngine {
    static let shared = CardEffectMotionEngine()

    private(set) var tilt: CGPoint = .zero
    private(set) var delayedTilt: CGPoint = .zero

    private let source: MotionInputProtocol
    private let systemState: GPUSystemState
    private var subscription: ObservationToken?
    private var systemObservation: ObservationToken?
    private var reference: CMAcceleration?
    private var warmupFrames = 0
    private var clients = 0
    private var frameInterval: TimeInterval = 0
    private var unappliedInterval: TimeInterval = 0

    private let warmupThreshold = 30
    private let sensitivity = 0.30

    private let smoothing = 0.33 // larger = snappier
    private let delaySmoothing = 0.05 // smaller = wordmark trails further

    private init(
        source: MotionInputProtocol = MotionInput.shared,
        systemState: GPUSystemState? = nil
    ) {
        self.source = source
        self.systemState = systemState ?? .shared
    }

    func retain() {
        clients += 1
        if clients == 1 { observeSystemState() }
    }

    func release() {
        clients = max(0, clients - 1)
        if clients == 0 { stopObservingSystemState() }
    }
}

private extension CardEffectMotionEngine {
    func observeSystemState() {
        systemObservation = systemState.observe { [weak self] in
            self?.applyFramePolicy()
        }
        applyFramePolicy()
    }

    func stopObservingSystemState() {
        systemObservation = nil
        stopUpdates()
    }

    func applyFramePolicy() {
        let decision = systemState.policyInputs(isVisible: true).decision
        frameInterval = 1 / TimeInterval(decision.framesPerSecond)

        guard decision.motionEnabled else {
            stopUpdates()
            tilt = .zero
            delayedTilt = .zero
            return
        }
        guard subscription == nil else { return }
        startUpdates()
    }

    func startUpdates() {
        reference = nil
        warmupFrames = 0
        unappliedInterval = 0
        tilt = .zero
        delayedTilt = .zero
        subscription = source.observe { [weak self] reading in
            MainActor.assumeIsolated {
                self?.receive(reading.gravity)
            }
        }
    }

    func stopUpdates() {
        subscription = nil
    }

    func receive(_ gravity: CMAcceleration) {
        unappliedInterval += source.updateInterval
        guard unappliedInterval >= frameInterval else { return }
        unappliedInterval = 0
        apply(gravity)
    }

    func apply(_ gravity: CMAcceleration) {
        guard let reference else {
            warmupFrames += 1
            if warmupFrames >= warmupThreshold { reference = gravity }
            return
        }

        let targetX = max(-1, min(1, (gravity.x - reference.x) / sensitivity))
        let targetY = max(-1, min(1, (reference.y - gravity.y) / sensitivity))

        tilt.x += (targetX - tilt.x) * smoothing
        tilt.y += (targetY - tilt.y) * smoothing

        delayedTilt.x += (tilt.x - delayedTilt.x) * delaySmoothing
        delayedTilt.y += (tilt.y - delayedTilt.y) * delaySmoothing
    }
}
