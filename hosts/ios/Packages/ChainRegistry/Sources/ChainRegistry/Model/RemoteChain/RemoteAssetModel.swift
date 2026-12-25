import Foundation
import SubstrateSdk

public struct RemoteAssetModel: Equatable, Codable, Hashable {
    // swiftlint:disable:next type_name
    public typealias Id = UInt64
    public typealias PriceId = String

    public let assetId: Id
    public let symbol: String
    public let precision: UInt16
    public let priceId: PriceId?
    public let type: String?
    public let typeExtras: JSON?

    public init(
        assetId: Id,
        symbol: String,
        precision: UInt16,
        priceId: PriceId?,
        type: String?,
        typeExtras: JSON?
    ) {
        self.assetId = assetId
        self.symbol = symbol
        self.precision = precision
        self.priceId = priceId
        self.type = type
        self.typeExtras = typeExtras
    }
}
