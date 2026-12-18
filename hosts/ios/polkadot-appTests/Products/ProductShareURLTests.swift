import Foundation
@testable import Products
import Testing

@testable import polkadot_app

@Suite("Product share link")
struct ProductShareURLTests {
    @Test("A product is shared on the web gateway of the build's stack", arguments: [
        ("dim2.paseo", "https://dim2.paseo.li/"),
        ("app.dim2.paseo", "https://paseo.li/app.dim2")
    ])
    func sharesOnTheStackGateway(product: String, expected: String) throws {
        let factory = try ProductHostFactory(stack: TestStacks.paseoNextV2())
        let host = try #require(factory.host(rawString: product))

        #expect(factory.shareURL(for: host)?.absoluteString == expected)
    }
}
