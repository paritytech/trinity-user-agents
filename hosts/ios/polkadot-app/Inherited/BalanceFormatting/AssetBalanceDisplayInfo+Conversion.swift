import Foundation
import Foundation_iOS
import ChainRegistry

extension AssetModel {
    var displayInfo: AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: 3,
            assetPrecision: Int16(bitPattern: precision),
            symbol: symbol,
            symbolValueSeparator: " ",
            symbolPosition: .suffix
        )
    }

    var digitalDollarDisplayInfo: AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: 2,
            assetPrecision: Int16(bitPattern: precision),
            symbol: PaymentAssetSymbol.current,
            symbolValueSeparator: " ",
            symbolPosition: .suffix
        )
    }
}

extension AssetModel {
    /// The digital dollar figure alone: fiat symbol in front, no asset symbol after it.
    ///
    /// The asset symbol is set separately and more quietly beside the figure (see `DSAmount`), so
    /// it must not be part of the formatted number.
    var digitalDollarFigureDisplayInfo: AssetBalanceDisplayInfo {
        .digitalDollarFigure(assetPrecision: Int16(bitPattern: precision))
    }
}

extension AssetBalanceDisplayInfo {
    /// The digital dollar figure for an asset counted in `assetPrecision`
    /// decimals; see ``AssetModel/digitalDollarFigureDisplayInfo``.
    static func digitalDollarFigure(assetPrecision: Int16) -> AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: 2,
            assetPrecision: assetPrecision,
            symbol: AppConfig.Brand.fiatSymbol,
            symbolValueSeparator: "",
            symbolPosition: .prefix
        )
    }
}

extension ChainAsset {
    var assetDisplayInfo: AssetBalanceDisplayInfo { asset.displayInfo }
}

extension AssetBalanceDisplayInfo {
    static var usd: AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: 2,
            assetPrecision: 2,
            symbol: AppConfig.Brand.fiatSymbol,
            symbolValueSeparator: "",
            symbolPosition: .prefix
        )
    }

    var withFiatSymbol: AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: displayPrecision,
            assetPrecision: assetPrecision,
            symbol: AppConfig.Brand.fiatSymbol,
            symbolValueSeparator: "",
            symbolPosition: .prefix
        )
    }

    var withoutSymbol: AssetBalanceDisplayInfo {
        AssetBalanceDisplayInfo(
            displayPrecision: displayPrecision,
            assetPrecision: assetPrecision,
            symbol: "",
            symbolValueSeparator: symbolValueSeparator,
            symbolPosition: symbolPosition
        )
    }
}
