import TipKit

enum TabBarTips {
    /// Transient: resets every launch, so no tip fires before the bar resolves its visibility.
    @Parameter(.transient)
    static var isBarShownAtRoot: Bool = false

    /// The bar's first layout places the center button, so "the bar is on screen" is not yet "the bar can
    /// be pointed at". Transient for the same reason: readiness never survives a launch.
    @Parameter(.transient)
    static var isBarLaidOut: Bool = false

    /// Transient: false while the Top bar fades or is hidden, so no tip points at a control of it.
    @Parameter(.transient)
    static var isTopBarShown: Bool = false

    /// Transient: set by the Docklet when a user tuck lands, and cleared when the bar leaves the tucked state.
    @Parameter(.transient)
    static var isUserTuckLanded: Bool = false

    /// Transient: set by the Docklet when an auto-hide tuck lands, and cleared when the bar leaves the tucked state.
    @Parameter(.transient)
    static var isAutoHideLanded: Bool = false

    /// The tip chain: the scan action first, then the Top bar's chain rings, then the Docklet tips. Single source of
    /// truth: the chrome builds its sequence from this, and Debug Settings resets eligibility across it.
    @MainActor
    static let steps: [TabBarTipStep] = [
        TabBarTipStep(tip: ScanActionTip(), anchor: .centerButton),
        TabBarTipStep(tip: ChainStatusTip(), anchor: .topBar),
        TabBarTipStep(tip: DockletTuckedTip(), anchor: .edgeGlow),
        TabBarTipStep(
            tip: DockletAutoHiddenTip(),
            anchor: .edgeGlow,
            onShow: { DockletTuckedTip().invalidate(reason: .actionPerformed) }
        )
    ]
}
