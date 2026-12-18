@testable import polkadot_app
import PolkadotUI
import UIKit

/// Records every state the screen is given, in order.
@MainActor
final class MinimalOnboardingViewSpy: UIViewController, MinimalOnboardingViewProtocol {
    typealias State = MinimalOnboardingViewModel.State

    private let recorder = DeviceSyncTestEventRecorder<State>()

    var states: [State] { recorder.snapshot }

    func didReceive(state: State) {
        recorder.record(state)
    }

    /// The first state from here on, or already given, that matches.
    @discardableResult
    func waitFor(_ matches: (State) -> Bool) async -> State {
        var count = 1
        while true {
            let states = await recorder.waitForCount(count)
            if matches(states[count - 1]) {
                return states[count - 1]
            }
            count += 1
        }
    }
}
