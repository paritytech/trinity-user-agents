import Testing
import TrUAPIHost
@testable import polkadot_app

private let chat = PrivilegedProductUsage.chat(chat: PlacedChat(roomId: "room", name: "Room"))
private let card = PrivilegedProductUsage.pocket(card: PinnedCard(cardId: "card", title: "Card"))

private let kindsByUsages: [([PrivilegedProductUsage], Set<ExecutableKind>)] = [
    ([], [.app]),
    ([.collectibles], [.app]),
    ([chat], [.app, .worker]),
    ([card], [.app, .widget, .worker]),
    ([chat, card], [.app, .widget, .worker])
]

struct PrivilegedProductsTests {
    /// A kind left out is an archive downloaded only when the user first opens the surface; one
    /// added for nothing is a download nobody reads.
    @Test(arguments: kindsByUsages)
    func keepsTheArchivesEachUsageRunsFrom(usages: [PrivilegedProductUsage], kinds: Set<ExecutableKind>) {
        #expect(PrivilegedProducts.executableKinds(for: usages) == kinds)
    }
}
