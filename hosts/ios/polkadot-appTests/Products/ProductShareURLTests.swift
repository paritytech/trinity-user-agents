import Foundation
@testable import Products
import Testing

@testable import polkadot_app

@Suite("Product share link")
struct ProductShareURLTests {
    @Test("A product is shared on the web gateway of the build's stack")
    func sharesOnTheStackGateway() throws {
        let factory = try ProductHostFactory(stack: TestStacks.paseoNextV2())
        let product = try #require(factory.host(label: "dim2"))
        let nested = try #require(factory.host(rawString: "app.dim2.paseo"))

        #expect(factory.shareURL(for: product)?.absoluteString == "https://dim2.paseo.li/")
        #expect(factory.shareURL(for: nested)?.absoluteString == "https://paseo.li/app.dim2")
    }
}
