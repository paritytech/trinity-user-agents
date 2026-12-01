import Coinage
import Foundation

/// Schedules no reclaim.
final class StubReclaimCoinsService: ReclaimCoinsServicing {
    func reclaim(coinKeys _: [Data], groupId _: CoinageTxGroupId) async throws {}
}
