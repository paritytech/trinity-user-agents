import SubstrateSdk

extension CoinagePallet {
    /// `Locked` carries `LockInfo { reason, until }` on chain; nothing here reads it, so it is skipped
    /// rather than modelled, which also keeps a payload change from turning every lock into a decode failure.
    enum AliasState: Decodable, Equatable, Sendable {
        case locked
        case unloaded

        init(from decoder: Decoder) throws {
            var container = try decoder.unkeyedContainer()

            let state = try container.decode(String.self)

            switch state {
            case "Locked":
                self = .locked
            case "Unloaded":
                self = .unloaded
            default:
                throw DecodingError.dataCorruptedError(
                    in: container,
                    debugDescription: "Unsupported alias state: \(state)"
                )
            }
        }
    }
}
