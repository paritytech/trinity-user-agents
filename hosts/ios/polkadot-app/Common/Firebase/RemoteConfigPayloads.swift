import Foundation

// Undeclared keys are ignored on decode, so fields added to a shared payload don't break older apps.
struct FundingConfigPayload: Decodable {
    let onrampUrl: String?
    let offrampUrl: String?
}
