import Foundation
import Testing

@testable import polkadot_app

@Suite("WebDeeplinkNormalizer Tests")
struct WebDeeplinkNormalizerTests {
    private let normalizer: WebDeeplinkNormalizer

    init() throws {
        let stack = try TestStacks.paseoNextV2()
        normalizer = WebDeeplinkNormalizer(appScheme: "polkadotapp", stack: stack)
    }

    @Test("Maps bare host first path segment to action")
    func mapsBareHostAction() throws {
        let url = try #require(URL(string: "https://paseo.li/pair?handshake=0xdeadbeef"))

        let normalized = try #require(normalizer.appSchemeDeeplink(from: url))

        #expect(normalized.scheme == "polkadotapp")
        #expect(normalized.host() == "pair")
        #expect(normalized.path().isEmpty)
        #expect(normalized.query() == "handshake=0xdeadbeef")
    }

    @Test("Keeps the rest of a nested action path")
    func keepsNestedActionPath() throws {
        let url = try #require(URL(string: "https://paseo.li/action/nested?id=1"))

        let normalized = try #require(normalizer.appSchemeDeeplink(from: url))

        #expect(normalized.host() == "action")
        #expect(normalized.path() == "/nested")
        #expect(normalized.query() == "id=1")
    }

    @Test("Maps bare host on http scheme too")
    func mapsHttpScheme() throws {
        let url = try #require(URL(string: "http://paseo.li/pair"))

        #expect(normalizer.appSchemeDeeplink(from: url)?.host() == "pair")
    }

    @Test("Rewrites only an action on the stack's own share host", arguments: [
        "https://paseo.li",
        "https://paseo.li/",
        "https://paseo.li/app.dim2/play",
        "https://pair.paseo.li/x",
        "https://dot.li/pair",
        "https://testnet.li/pair",
        "https://polkadot.network/pair",
        "polkadotapp://pair"
    ])
    func rewritesOnlyAnActionOnTheShareHost(link: String) throws {
        let url = try #require(URL(string: link))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Rewrites nothing when the bundled stack could not be opened")
    func rewritesNothingWithoutAStack() throws {
        let url = try #require(URL(string: "https://paseo.li/pair"))
        let normalizer = WebDeeplinkNormalizer(appScheme: "polkadotapp", stack: nil)

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }
}
