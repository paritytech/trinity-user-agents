import GPURendering
import MetalKit

extension CoinageCoinsView.Coordinator {
    func visibilityChanged(_ visible: Bool) {
        isVisible = visible
        applyPolicy()
    }

    /// A tab switch keeps the view alive out of the window, so the renderer and the drawables
    /// are given back here rather than when the view is dismantled.
    func windowPresenceChanged(_ inWindow: Bool) {
        wantsRenderer = inWindow && view != nil

        guard wantsRenderer else {
            view?.isPaused = true
            view?.releaseDrawables()
            renderer = nil
            endMovementReport()
            return
        }

        if renderer == nil { loadRenderer() }
    }

    /// Asks the frame policy whether this field draws now, and applies the answer to the tilt and the view.
    func applyPolicy() {
        let inputs = systemState.policyInputs(isVisible: isVisible)
        isAppActive = inputs.isAppActive
        decision = inputs.decision

        if decision.isRunning, decision.motionEnabled {
            startTilt()
        } else {
            tilt.stop()
        }

        if decision.isRunning {
            run()
        } else {
            view?.isPaused = true
        }
    }
}

private extension CoinageCoinsView.Coordinator {
    /// The studio turns with the phone even when nothing else is moving, and the view sleeps
    /// whenever nothing is moving, so motion has to wake it rather than be waited for.
    func startTilt() {
        tilt.onMove = { [weak self] in self?.run() }
        tilt.start()
    }
}
