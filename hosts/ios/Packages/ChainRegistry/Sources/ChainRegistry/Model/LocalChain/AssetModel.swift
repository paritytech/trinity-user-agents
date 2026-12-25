import Foundation
import SubstrateSdk

public struct AssetModel: Equatable, Codable, Hashable {
    public enum Source: String, Codable {
        case remote
        case user
    }

    // swiftlint:disable:next type_name
    public typealias Id = UInt64
    public typealias PriceId = String

    public static let utilityAssetId: Id = 0

    public let assetId: Id
    public let symbol: String
    public let precision: UInt16
    public let priceId: PriceId?
    public let type: String?
    public let typeExtras: JSON?

    // local properties
    public let enabled: Bool
    public let source: Source

    public var isUtility: Bool { assetId == Self.utilityAssetId }

    public init(
        assetId: Id,
        symbol: String,
        precision: UInt16,
        priceId: PriceId?,
        type: String?,
        typeExtras: JSON?,
        enabled: Bool,
        source: Source
    ) {
        self.assetId = assetId
        self.symbol = symbol
        self.precision = precision
        self.priceId = priceId
        self.type = type
        self.typeExtras = typeExtras
        self.enabled = enabled
        self.source = source
    }

    public init(remoteModel: RemoteAssetModel, enabled: Bool) {
        assetId = remoteModel.assetId
        symbol = remoteModel.symbol
        precision = remoteModel.precision
        priceId = remoteModel.priceId
        type = remoteModel.type
        typeExtras = remoteModel.typeExtras
        self.enabled = enabled
        source = .remote
    }

    public var hasPrice: Bool {
        priceId != nil
    }
}

public extension AssetModel {
    var decimalPrecision: Int16 {
        Int16(bitPattern: precision)
    }
}

public extension AssetModel {
    func byChanging(enabled: Bool) -> AssetModel {
        .init(
            assetId: assetId,
            symbol: symbol,
            precision: precision,
            priceId: priceId,
            type: type,
            typeExtras: typeExtras,
            enabled: enabled,
            source: source
        )
    }
}
