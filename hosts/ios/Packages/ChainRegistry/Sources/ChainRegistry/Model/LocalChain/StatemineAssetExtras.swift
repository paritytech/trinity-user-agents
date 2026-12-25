import Foundation

public struct StatemineAssetExtras: Codable {
    public let assetId: String
    public let palletName: String?

    public init(assetId: String, palletName: String?) {
        self.assetId = assetId
        self.palletName = palletName
    }
}
