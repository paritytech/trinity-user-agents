import Foundation
import Testing
@testable import Coinage

/// Pins the wire shape `indiv_pallet_coinage::AliasState` has had since its first release, the same payload
/// Android's `OnChainAliasStateDecodeTest` decodes.
struct AliasStateDecodeTests {
    struct Case: Sendable {
        let json: String
        let expected: CoinagePallet.AliasState
    }

    @Test(
        "Decodes both variants, ignoring the lock payload",
        arguments: [
            Case(
                json: #"["Locked", {"reason": ["FailedDispatch", {"retries": "3"}], "until": "1765000000"}]"#,
                expected: .locked
            ),
            Case(json: #"["Unloaded", null]"#, expected: .unloaded)
        ]
    )
    func decodesVariant(_ testCase: Case) throws {
        let decoded = try JSONDecoder().decode(
            CoinagePallet.AliasState.self,
            from: Data(testCase.json.utf8)
        )
        #expect(decoded == testCase.expected)
    }

    @Test("An unknown variant is a decode error, not a silent default")
    func unknownVariantThrows() {
        #expect(throws: DecodingError.self) {
            try JSONDecoder().decode(CoinagePallet.AliasState.self, from: Data(#"["Frozen", null]"#.utf8))
        }
    }
}
