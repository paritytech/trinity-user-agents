/// Where a tip's popover points. The center button anchor is a layout guide the chrome places over the
/// resting button; the Top bar anchor is the chain rings' view, which the chrome does not own, so it arrives
/// as a closure. The Edge glow is the Docklet's tuck target.
enum TabBarTipAnchor {
    case centerButton
    case topBar
    case edgeGlow
}
