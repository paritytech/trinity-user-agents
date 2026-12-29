import Foundation
import SubstrateSdk
import TrUAPIHost

protocol GetcashFundingAdopting: Sendable {
    @discardableResult
    func adoptGetcashFunding(providerId: ProductId, values: [ProductValue]) async throws -> [String]
    func adoptGetcashHistory(
        providerId: ProductId,
        topUps: [SettledTopUp],
        payments: [SettledPayment]
    ) async throws
}

extension TrUAPIHostRuntime: GetcashFundingAdopting {}

/// Hands the core what getcash kept in UserDefaults, where product storage lived before the core held it:
/// the core stores the values as getcash's and takes over the funding its jobs still owe. The top-ups and
/// payments the app settled for getcash go with them, as its funding history.
///
/// The values are removed only once the core took both, so a launch that fails leaves them for the next one.
struct GetcashFundingAdoption {
    /// A stored key is `<fieldPrefix><productId>.<key>`, and the id has dots of its own: getcash's keys all
    /// start alike.
    static let fieldPrefix = "io.polkadotapp.ProductStorage."
    private static let keyMarker = ".getsome"

    private let defaults: UserDefaults
    private let records: GetcashRecordsProviding
    private let logger: LoggerProtocol

    init(defaults: UserDefaults = .standard, records: GetcashRecordsProviding, logger: LoggerProtocol) {
        self.defaults = defaults
        self.records = records
        self.logger = logger
    }

    func adoptStored(into core: GetcashFundingAdopting) async {
        for (product, stored) in storedByProduct() {
            do {
                let providerId = try ProductId(product)
                let topUps = try await records.settledTopUps(productId: providerId)
                let payments = try await records.settledPayments(productId: providerId)
                // The history leaves out what belongs to a session, so the sessions come first.
                let adopted = try await core.adoptGetcashFunding(providerId: providerId, values: stored.map(\.value))
                try await core.adoptGetcashHistory(providerId: providerId, topUps: topUps, payments: payments)
                logger.debug("[funding] the core took over \(adopted.count) getcash funding sessions")
                stored.forEach { defaults.removeObject(forKey: $0.field) }
            } catch {
                logger.error("[funding] the core did not take over what getcash stored: \(error)")
            }
        }
    }
}

private extension GetcashFundingAdoption {
    struct StoredValue {
        let field: String
        let product: String
        let value: ProductValue
    }

    func storedByProduct() -> [String: [StoredValue]] {
        let stored = defaults.dictionaryRepresentation().keys
            .filter { $0.hasPrefix(Self.fieldPrefix) }
            .sorted()
            .compactMap(storedValue)
        return Dictionary(grouping: stored, by: \.product)
    }

    func storedValue(field: String) -> StoredValue? {
        let owned = field.dropFirst(Self.fieldPrefix.count)
        guard let marker = owned.range(of: Self.keyMarker), marker.lowerBound > owned.startIndex else {
            return nil
        }
        // Removing a value the core cannot read would lose what it holds.
        guard let hex = defaults.string(forKey: field), let bytes = Self.bytes(hex: hex) else {
            logger.error("[funding] a value getcash stored does not read as hex and stays where it is")
            return nil
        }
        let key = String(owned[owned.index(after: marker.lowerBound)...])
        return StoredValue(
            field: field,
            product: String(owned[..<marker.lowerBound]),
            value: ProductValue(key: key, value: bytes)
        )
    }

    /// Strict, so a value that is not hex is never read as other bytes.
    static func bytes(hex: String) -> Data? {
        let digits = Array((hex.hasPrefix("0x") ? hex.dropFirst(2) : Substring(hex)).utf8)
        guard digits.count.isMultiple(of: 2) else { return nil }
        var bytes = Data(capacity: digits.count / 2)
        for index in stride(from: 0, to: digits.count, by: 2) {
            guard
                let high = Character(UnicodeScalar(digits[index])).hexDigitValue,
                let low = Character(UnicodeScalar(digits[index + 1])).hexDigitValue
            else { return nil }
            bytes.append(UInt8(high << 4 | low))
        }
        return bytes
    }
}
