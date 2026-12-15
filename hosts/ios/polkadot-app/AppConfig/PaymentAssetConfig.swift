import Foundation
import os

struct PaymentAssetConfig: Equatable {
    let symbol: String?
    let squareIconURL: URL?
    let wideIconURL: URL?

    init(symbol: String?, squareIconURL: URL?, wideIconURL: URL?) {
        self.symbol = symbol
        self.squareIconURL = squareIconURL
        self.wideIconURL = wideIconURL
    }

    init?(payload: Payload) {
        let symbol = payload.symbol.flatMap(Self.nonEmpty)
        let squareIconURL = payload.iconSquareUrl.flatMap(Self.webURL)
        let wideIconURL = payload.iconWideUrl.flatMap(Self.webURL)

        guard symbol != nil || squareIconURL != nil || wideIconURL != nil else {
            return nil
        }

        self.init(symbol: symbol, squareIconURL: squareIconURL, wideIconURL: wideIconURL)
    }
}

extension PaymentAssetConfig {
    struct Payload: Decodable {
        let symbol: String?
        let iconSquareUrl: String?
        let iconWideUrl: String?
    }
}

private extension PaymentAssetConfig {
    static func nonEmpty(_ value: String) -> String? {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    static func webURL(_ value: String) -> URL? {
        guard
            let trimmed = nonEmpty(value),
            let url = URL(string: trimmed),
            let scheme = url.scheme?.lowercased(),
            ["https", "http"].contains(scheme),
            url.host() != nil
        else {
            return nil
        }

        return url
    }
}

enum PaymentAssetSymbol {
    private static let value = OSAllocatedUnfairLock(initialState: AppConfig.Brand.cashSymbol)

    static var current: String {
        value.withLock { $0 }
    }

    static func update(_ symbol: String) {
        value.withLock { $0 = symbol }
    }
}
