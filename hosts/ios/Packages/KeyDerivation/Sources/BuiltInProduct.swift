import Foundation
import TrUAPIHost

/// Governance-reserved product identities for built-in app features, declared
/// for when those features migrate to the product scheme. The personhood id is
/// the stack's own. Coinage keeps its own derivation layout for now.
public enum BuiltInProduct {
    /// PoI (DIM1).
    public static func poi(for tld: String) throws -> ProductId {
        try productIdFromName(name: "poi", networkSuffix: tld)
    }

    /// Funding.
    public static func fund(for tld: String) throws -> ProductId {
        try productIdFromName(name: "fund", networkSuffix: tld)
    }

    /// Chat — per-chat statement and upload accounts.
    public static func chat(for tld: String) throws -> ProductId {
        try productIdFromName(name: "chat", networkSuffix: tld)
    }
}
