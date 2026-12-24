import Foundation
import SubstrateSdk

/// Ring state is keyed per ring so vouchers sharing one collapse into a single request; the alias row
/// is keyed by derivation index because the alias is derived from the voucher's secret, not its member key.
enum SubscriptionKey: Hashable {
    case member(publicKey: PublicKey)
    case ringStatus(recycler: RecyclerKey)
    case unloadedCount(recycler: RecyclerKey)
    case alias(index: CoinageKeyIndex)

    static let separator = ":"

    init?(mappingKey: String) {
        let components = mappingKey.split(separator: Self.separator)

        guard let type = components.first else { return nil }

        switch type {
        case "m":
            guard components.count == 2, let publicKey = try? Data(hexString: String(components[1])) else {
                return nil
            }
            self = .member(publicKey: publicKey)
        case "rs":
            guard let recycler = Self.recycler(from: components.dropFirst()) else { return nil }
            self = .ringStatus(recycler: recycler)
        case "uc":
            guard let recycler = Self.recycler(from: components.dropFirst()) else { return nil }
            self = .unloadedCount(recycler: recycler)
        case "a":
            guard components.count == 2,
                  let index = try? CoinageKeyIndex.fromString(String(components[1]))
            else { return nil }
            self = .alias(index: index)
        default:
            return nil
        }
    }

    var mappingKey: String {
        switch self {
        case let .member(publicKey):
            ["m", publicKey.toHex()].joined(separator: Self.separator)
        case let .ringStatus(recycler):
            (["rs"] + Self.components(of: recycler)).joined(separator: Self.separator)
        case let .unloadedCount(recycler):
            (["uc"] + Self.components(of: recycler)).joined(separator: Self.separator)
        case let .alias(index):
            ["a", index.toString()].joined(separator: Self.separator)
        }
    }
}

private extension SubscriptionKey {
    static func components(of recycler: RecyclerKey) -> [String] {
        ["\(recycler.exponent)", "\(recycler.index)"]
    }

    static func recycler(from components: some Collection<Substring>) -> RecyclerKey? {
        let values = Array(components)

        guard values.count == 2,
              let exponent = Int16(values[0]),
              let index = UInt32(values[1])
        else { return nil }

        return RecyclerKey(exponent: exponent, index: index)
    }
}
