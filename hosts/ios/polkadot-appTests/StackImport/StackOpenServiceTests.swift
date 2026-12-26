import Foundation
import Testing

@testable import polkadot_app

@MainActor
struct StackOpenServiceTests {
    @Test("takes a stack link whole, and leaves the app's other links to their own handlers")
    func links() async throws {
        let stackLink = try #require(URL(string: "polkadotapp://stack?key=0x2b&url=https%3A%2F%2Fa.example%2Fs.json"))
        let pairLink = try #require(URL(string: "polkadotapp://pair?handshake=00"))
        let opened = AsyncStream<URL>.makeStream()
        let service = StackOpenService { opened.continuation.yield($0) }

        #expect(!service.handle(url: pairLink))
        #expect(service.handle(url: stackLink))

        var links = opened.stream.makeAsyncIterator()
        #expect(await links.next() == stackLink)
    }
}
