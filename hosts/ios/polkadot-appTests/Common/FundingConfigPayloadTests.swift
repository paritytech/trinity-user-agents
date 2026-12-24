import Foundation
import Testing

@testable import polkadot_app

struct FundingConfigPayloadTests {
    @Test
    func extraNonStringFieldsKeepDestinations() throws {
        let json = """
        {
          "onrampUrl": "getcashnow.dot",
          "offrampUrl": "getcashnow.dot/#/withdraw",
          "providers": ["fundtest-provider"]
        }
        """

        let payload = try JSONDecoder().decode(FundingConfigPayload.self, from: Data(json.utf8))

        #expect(payload.onrampUrl == "getcashnow.dot")
        #expect(payload.offrampUrl == "getcashnow.dot/#/withdraw")
    }
}
