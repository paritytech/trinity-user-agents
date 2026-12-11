import Foundation
import PolkadotUI
import Testing
@testable import polkadot_app

private struct ResolutionCase: Sendable {
    let derived: TabBarFoldDerived
    let override: TabBarFoldOverride
    let isAlwaysShown: Bool
    let expected: TabBarVisibilityState
}

private let resolutionCases: [ResolutionCase] = [
    ResolutionCase(derived: .none, override: .none, isAlwaysShown: false, expected: .shown),
    ResolutionCase(derived: .none, override: .tucked, isAlwaysShown: false, expected: .tucked),
    ResolutionCase(derived: .none, override: .shown, isAlwaysShown: false, expected: .shown),
    ResolutionCase(derived: .tucked, override: .none, isAlwaysShown: false, expected: .tucked),
    ResolutionCase(derived: .tucked, override: .tucked, isAlwaysShown: false, expected: .tucked),
    ResolutionCase(derived: .tucked, override: .shown, isAlwaysShown: false, expected: .shown),
    ResolutionCase(derived: .hidden, override: .none, isAlwaysShown: false, expected: .hidden),
    ResolutionCase(derived: .hidden, override: .tucked, isAlwaysShown: false, expected: .hidden),
    ResolutionCase(derived: .hidden, override: .shown, isAlwaysShown: false, expected: .hidden),
    ResolutionCase(derived: .none, override: .none, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .none, override: .tucked, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .none, override: .shown, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .tucked, override: .none, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .tucked, override: .tucked, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .tucked, override: .shown, isAlwaysShown: true, expected: .shown),
    ResolutionCase(derived: .hidden, override: .none, isAlwaysShown: true, expected: .hidden),
    ResolutionCase(derived: .hidden, override: .tucked, isAlwaysShown: true, expected: .hidden),
    ResolutionCase(derived: .hidden, override: .shown, isAlwaysShown: true, expected: .hidden),
]

@Suite("TabBarVisibilityState")
struct TabBarVisibilityStateTests {
    @Test("Every fold and override resolves as specified, with Always shown off and on", arguments: resolutionCases)
    private func resolvesStateForFoldOverrideAndAlwaysShown(_ testCase: ResolutionCase) {
        let state = TabBarVisibilityState(
            derived: testCase.derived,
            override: testCase.override,
            isAlwaysShown: testCase.isAlwaysShown
        )
        #expect(state == testCase.expected)
    }

    @Test("Only a tucked bar carries its tuck to the next screen")
    func onlyTuckedBarCarriesOverride() {
        #expect(TabBarVisibilityState.tucked.carriedOverride(isAlwaysShown: false) == .tucked)
        #expect(TabBarVisibilityState.shown.carriedOverride(isAlwaysShown: false) == .none)
        #expect(TabBarVisibilityState.hidden.carriedOverride(isAlwaysShown: false) == .none)
    }

    @Test("Nothing carries to the next screen while the bar is always shown", arguments: [
        TabBarVisibilityState.shown,
        TabBarVisibilityState.tucked,
        TabBarVisibilityState.hidden,
    ])
    func alwaysShownCarriesNothing(_ state: TabBarVisibilityState) {
        #expect(state.carriedOverride(isAlwaysShown: true) == .none)
    }

    @Test("A tucked bar stays tucked on a normal screen")
    func tuckedCarriesToNormalScreen() {
        let carried = TabBarVisibilityState.tucked.carriedOverride(isAlwaysShown: false)
        #expect(TabBarVisibilityState(derived: .none, override: carried, isAlwaysShown: false) == .tucked)
    }

    @Test("A shown bar shows on a root")
    func shownCarriesToRootAsShown() {
        let carried = TabBarVisibilityState.shown.carriedOverride(isAlwaysShown: false)
        #expect(TabBarVisibilityState(derived: .none, override: carried, isAlwaysShown: false) == .shown)
    }

    @Test("Leaving a hidden chat for a root shows the bar")
    func hiddenToRootIsShown() {
        let carried = TabBarVisibilityState.hidden.carriedOverride(isAlwaysShown: false)
        #expect(TabBarVisibilityState(derived: .none, override: carried, isAlwaysShown: false) == .shown)
    }

    @Test("A shown bar tucks on a mounted product")
    func shownToMountedProductIsTucked() {
        let carried = TabBarVisibilityState.shown.carriedOverride(isAlwaysShown: false)
        #expect(TabBarVisibilityState(derived: .tucked, override: carried, isAlwaysShown: false) == .tucked)
    }

    @Test("Only a swap between tucked and hidden is written without animation")
    func offScreenSwapIsTuckedAndHiddenOnly() {
        #expect(TabBarVisibilityState.tucked.isOffScreenSwap(to: .hidden))
        #expect(TabBarVisibilityState.hidden.isOffScreenSwap(to: .tucked))
        #expect(!TabBarVisibilityState.shown.isOffScreenSwap(to: .hidden))
        #expect(!TabBarVisibilityState.hidden.isOffScreenSwap(to: .shown))
        #expect(!TabBarVisibilityState.shown.isOffScreenSwap(to: .tucked))
    }

    @Test("A shown bar publishes its resting height above the safe area as clearance")
    func shownClearanceIsRestingHeightAboveSafeArea() {
        let clearance = TabBarVisibilityState.shown.bottomClearance(bottomSafeAreaInset: 34)
        let expected: CGFloat = DSTabBarStyle.restingHeight(bottomSafeAreaInset: 34) - 34
        #expect(clearance == expected)
    }

    @Test("A tucked bar publishes no clearance")
    func tuckedClearanceIsZero() {
        #expect(TabBarVisibilityState.tucked.bottomClearance(bottomSafeAreaInset: 34) == 0)
    }

    @Test("A hidden bar publishes no clearance")
    func hiddenClearanceIsZero() {
        #expect(TabBarVisibilityState.hidden.bottomClearance(bottomSafeAreaInset: 34) == 0)
    }
}
