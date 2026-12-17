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

    @Test("Ignores Polkadot's share host on another network")
    func rejectsPolkadotHostOnAnotherNetwork() throws {
        let url = try #require(URL(string: "https://dot.li/pair"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Leaves a product share link in the gateway path to the product handlers")
    func leavesProductShareLink() throws {
        let url = try #require(URL(string: "https://paseo.li/app.dim2/play"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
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

    @Test("Returns nil without action path")
    func rejectsEmptyPath() throws {
        let bare = try #require(URL(string: "https://paseo.li"))
        let slash = try #require(URL(string: "https://paseo.li/"))

        #expect(normalizer.appSchemeDeeplink(from: bare) == nil)
        #expect(normalizer.appSchemeDeeplink(from: slash) == nil)
    }

    @Test("Ignores subdomain hosts")
    func rejectsSubdomainHost() throws {
        let url = try #require(URL(string: "https://pair.paseo.li/x"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Ignores foreign hosts")
    func rejectsForeignHost() throws {
        let url = try #require(URL(string: "https://polkadot.network/pair"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Ignores another network's share host")
    func rejectsAnotherNetworksHost() throws {
        let url = try #require(URL(string: "https://testnet.li/pair"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Rewrites nothing when the bundled stack could not be opened")
    func rewritesNothingWithoutAStack() throws {
        let url = try #require(URL(string: "https://paseo.li/pair"))
        let normalizer = WebDeeplinkNormalizer(appScheme: "polkadotapp", stack: nil)

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }

    @Test("Ignores app scheme urls")
    func rejectsAppScheme() throws {
        let url = try #require(URL(string: "polkadotapp://pair"))

        #expect(normalizer.appSchemeDeeplink(from: url) == nil)
    }
}
