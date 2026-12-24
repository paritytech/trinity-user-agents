import Foundation
import PolkadotUI

enum TabBarVisibilityState: Equatable {
    case shown
    case tucked
    case hidden
}

enum TabBarFoldOverride: Equatable {
    case none
    case tucked
    case shown
}

enum TabBarFoldDerived: Equatable {
    case none
    case tucked
    case hidden
}

extension TabBarVisibilityState {
    /// The state a bar shows for a screen's derived fold and the user's override; a derived hide wins. While the
    /// bar is always shown, a tuck holds only while the keyboard is up and every other fold resolves to shown.
    init(derived: TabBarFoldDerived, override: TabBarFoldOverride, isAlwaysShown: Bool, isKeyboardUp: Bool) {
        guard derived != .hidden else {
            self = .hidden
            return
        }
        guard !isAlwaysShown else {
            self = override == .tucked && isKeyboardUp ? .tucked : .shown
            return
        }
        switch override {
        case .tucked:
            self = .tucked
        case .shown:
            self = .shown
        case .none:
            self = derived.defaultState
        }
    }

    /// The space a shown bar keeps between its top edge and the content above it.
    static let clearanceGap: CGFloat = 8

    /// The Clearance a bar in this state publishes for its content. A shown bar takes its resting height above the
    /// bottom safe area plus `clearanceGap`; a tucked or hidden bar takes none.
    func bottomClearance(bottomSafeAreaInset: CGFloat) -> CGFloat {
        guard self == .shown else {
            return 0
        }
        let restingHeight = DSTabBarStyle.restingHeight(bottomSafeAreaInset: bottomSafeAreaInset)
        return restingHeight - bottomSafeAreaInset + Self.clearanceGap
    }

    /// The override a new screen starts with when the bar comes from this state. Only a tucked bar carries over,
    /// so the new screen's derived state decides otherwise. Nothing carries while the bar is always shown.
    func carriedOverride(isAlwaysShown: Bool) -> TabBarFoldOverride {
        guard !isAlwaysShown, self == .tucked else {
            return .none
        }
        return .tucked
    }

    /// A swap between tucked and hidden keeps the bar off screen at both ends, so it is written without animation.
    func isOffScreenSwap(to other: TabBarVisibilityState) -> Bool {
        (self == .tucked && other == .hidden) || (self == .hidden && other == .tucked)
    }
}

extension TabBarFoldDerived {
    /// The state a derived fold shows when the user has not overridden it.
    var defaultState: TabBarVisibilityState {
        switch self {
        case .none:
            .shown
        case .tucked:
            .tucked
        case .hidden:
            .hidden
        }
    }
}
