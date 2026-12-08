import Foundation
import Testing
import TrUAPIHost

struct HostBridgeDefaultsTests {
    /// An app that never implemented cards must say so, not pretend it covered or turned one.
    @Test
    func defaultExpandedCardIsUnsupported() async throws {
        let bridge: HostBridge = StubHostBridge()

        let cover = try await bridge.setExpandedCardCovered(covered: true)
        let turn = try await bridge.turnExpandedCard(side: .back)

        #expect(cover == .unsupported && turn == .unsupported)
    }

    /// A host that picks contacts but never lists usernames must say so, not
    /// hand the game product an empty list.
    @Test
    func defaultContactUsernamesIsUnsupported() throws {
        let bridge: ContactsHostBridge = PickContactsBridge()

        let listing = try bridge.contactUsernames(productId: ProductId("dim2.dot"))

        #expect(listing == .unsupported)
    }
}

private final class PickContactsBridge: ContactsHostBridge, @unchecked Sendable {
    func pickContact(productId _: ProductId) async throws -> HostContactPick {
        .dismissed
    }
}
