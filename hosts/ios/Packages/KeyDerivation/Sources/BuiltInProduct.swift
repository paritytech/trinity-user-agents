import Foundation
import TrUAPIHost

/// Governance-reserved product identities for built-in app features, declared
/// for when those features migrate to the product scheme. The personhood id is
/// the stack's own. Coinage keeps its own derivation layout for now.
public enum BuiltInProduct {
    /// PoI (DIM1).
    public static func poi(on stack: Stack) throws -> ProductId {
        try stack.productIdFromName(name: "poi")
    }

    /// Funding.
    public static func fund(on stack: Stack) throws -> ProductId {
        try stack.productIdFromName(name: "fund")
    }

    /// Chat — per-chat statement and upload accounts.
    public static func chat(on stack: Stack) throws -> ProductId {
        try stack.productIdFromName(name: "chat")
    }
}
