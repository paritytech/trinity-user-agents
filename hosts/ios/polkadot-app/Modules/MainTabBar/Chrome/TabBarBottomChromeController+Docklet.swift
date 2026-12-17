import UIKit
import SwiftUI

extension TabBarBottomChromeController {
    /// Opens `kind`, first restoring a tucked Docklet so the panel opens on a shown bar.
    func openPanelShowingDocklet(_ kind: TabBarPanelKind) {
        if foldController.isTucked {
            foldController.setUserOverride(.shown)
        }
        setPanel(kind)
    }

    /// Resolves the visibility state a context would settle on, without committing it, used to
    /// drive the offset alongside a navigation transition.
    func resolvedState(for context: TabBarChromeContext) -> TabBarVisibilityState {
        foldController.resolvedState(for: context)
    }

    /// Moves the chrome toward `state` in sync with a navigation transition. Unlike `apply(state:)`
    /// it runs no animator of its own, so the caller's transition coordinator owns the timing.
    func setInteractiveTarget(_ state: TabBarVisibilityState) {
        foldController.setInteractiveTarget(state)
    }

    /// Starts the content fade toward `target` with the animation of the transition that set it. A target with
    /// instant timing lands at once.
    func applyContentFade(_ target: DockletContentFadeTarget) {
        switch target.timing {
        case .instant:
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) {
                barModel.contentFade.opacity = target.opacity
            }
        case let .linear(duration):
            withAnimation(.linear(duration: duration)) {
                barModel.contentFade.opacity = target.opacity
            }
        }
    }

    /// Height the bar occupies at the bottom edge once it has settled in the state `context` resolves to. Drags and
    /// panel animations move the chrome without changing it; it changes when the Docklet settles on a state.
    func restingBarHeight(for context: TabBarChromeContext) -> CGFloat {
        view.safeAreaInsets.bottom + bottomClearance(for: context)
    }

    /// The Clearance the bar publishes for `context`, which is zero unless the bar resolves to shown.
    func bottomClearance(for context: TabBarChromeContext) -> CGFloat {
        resolvedState(for: context).bottomClearance(bottomSafeAreaInset: view.safeAreaInsets.bottom)
    }
}

// MARK: - Auto-hide settings

extension TabBarBottomChromeController {
    func setAlwaysShown(_ isOn: Bool) {
        foldController.setAlwaysShown(isOn)
    }

    func setSettingsSheetOpen(_ isOpen: Bool) {
        foldController.setSettingsSheetOpen(isOpen)
    }

    func setSettingsTabSelected(_ isSelected: Bool) {
        foldController.setSettingsTabSelected(isSelected)
    }
}

extension DockletEdge {
    /// The tip arrow side that points from the Docklet tip toward this edge.
    var popoverArrowDirection: UIPopoverArrowDirection {
        switch self {
        case .right:
            .right
        }
    }
}
