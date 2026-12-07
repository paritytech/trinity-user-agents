import Foundation
import KeyDerivation
import SubstrateSdk

public struct SignVrfPayload: Equatable, Codable {
    public let account: ProductAccountId
    @HexCodable public var transcriptLabel: Data
    public let items: [VrfTranscriptItem]

    public init(account: ProductAccountId, transcriptLabel: Data, items: [VrfTranscriptItem]) {
        self.account = account
        _transcriptLabel = HexCodable(wrappedValue: transcriptLabel)
        self.items = items
    }
}
