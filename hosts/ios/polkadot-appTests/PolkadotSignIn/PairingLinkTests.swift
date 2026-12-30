import Foundation
import Testing
@testable import polkadot_app

struct PairingLinkTests {
    @Test("Only app links open the pairing sheet", arguments: [
        (DeeplinkTestSchemes.active, "pair", true),
        (DeeplinkTestSchemes.other, "pair", true),
        (DeeplinkTestSchemes.active, "other", false),
        ("https", "pair", false)
    ])
    func pairingLink(scheme: String, host: String, accepted: Bool) throws {
        let url = try #require(URL(string: "\(scheme)://\(host)?handshake=0xdeadbeef"))

        #expect(PolkadotSignInService().handle(url: url) == accepted)
    }
}
