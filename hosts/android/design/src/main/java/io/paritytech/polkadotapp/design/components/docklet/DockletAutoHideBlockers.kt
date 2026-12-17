package io.paritytech.polkadotapp.design.components.docklet

class DockletAutoHideBlockers(
    val enabled: Boolean,
    val settingsOpen: Boolean,
    val shownAtRest: Boolean,
    val searchOpen: Boolean,
    val keyboardUp: Boolean,
    val tipShown: Boolean,
    val panelExpanded: Boolean,
    val touchExploration: Boolean,
    val resumed: Boolean,
) {
    val blocksIntroduction: Boolean
        get() = !shownAtRest || !resumed || searchOpen || keyboardUp || tipShown || panelExpanded || touchExploration

    val blocked: Boolean get() = !enabled || settingsOpen || blocksIntroduction
}
