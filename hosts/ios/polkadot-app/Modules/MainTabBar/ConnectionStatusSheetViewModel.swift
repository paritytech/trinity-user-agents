import Observation
import PolkadotUI

/// Live chain connection rows shared between the presenter, which receives every update, and the
/// connection status sheet or the networks popover, which render whichever rows are current while on screen.
@MainActor
@Observable
final class ConnectionStatusSheetViewModel {
    var rows: [ChainConnectionStatusViewModel] = []
}
