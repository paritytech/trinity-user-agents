import Foundation
import Testing
import TrUAPIHost

struct ProductIdTests {
    @Test(arguments: [
        (" PEOPL.DOT ", "peopl.dot"),
        ("\u{00a0}App.Peopl.DOT\u{2003}", "app.peopl.dot"),
        ("Worker.Arena.Coinflip.PASEO", "worker.arena.coinflip.paseo"),
        (" LOCALHOST:3000 ", "localhost:3000"),
        ("game.paseo", "game.paseo")
    ])
    func acceptedSpellingsPreserveCanonicalIdentity(input: String, expected: String) throws {
        #expect(try ProductId(input).rawValue == expected)
    }

    @Test(arguments: [
        (" \t\n ", ProductIdError.Empty(message: "product_id must not be empty")),
        (" Bad_ID.DOT ", ProductIdError.Invalid(
            message: "product_id must be a name of DNS labels ending in a TLD, or a localhost identifier, got \" Bad_ID.DOT \""
        )),
        ("localhost:3000.evil.dot", ProductIdError.Invalid(
            message: "product_id must be a name of DNS labels ending in a TLD, or a localhost identifier, got \"localhost:3000.evil.dot\""
        )),
        (String(repeating: "a", count: 257), ProductIdError.TooLong(
            message: "product_id must be at most 256 bytes, got 257"
        ))
    ])
    func invalidIdentityPreservesTypedRejection(input: String, expected: ProductIdError) {
        #expect(throws: expected) {
            try ProductId(input)
        }
    }

    @Test
    func maximumLengthIdentityIsNormalizedWithoutTruncation() throws {
        let label = String(repeating: "a", count: 63)
        let finalLabel = String(repeating: "a", count: 60)
        let identity = "\(label).\(label).\(label).\(finalLabel).dot"

        #expect(try ProductId(" \(identity.uppercased()) ").rawValue == identity)
    }

    @Test
    func equalIdsShareNativeDictionaryEntries() throws {
        let original = try ProductId("peopl.dot")
        let canonical = try ProductId("peopl.dot")

        #expect([original: "grant"][canonical] == "grant")
    }

    @Test
    func executableIdentitySurvivesSerialization() throws {
        let original = try ProductId("app.peopl.paseo")
        let encoded = try JSONEncoder().encode(original)

        #expect(encoded == Data("\"app.peopl.paseo\"".utf8))
        #expect(try JSONDecoder().decode(ProductId.self, from: encoded) == original)
    }

    @Test
    func ffiRoundTripPreservesNativeValue() throws {
        let original = try ProductId("worker.peopl.dot")
        let lowered = FfiConverterTypeProductId_lower(original)

        #expect(try FfiConverterTypeProductId_lift(lowered) == original)
    }
}
