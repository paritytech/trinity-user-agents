import Foundation
import SubstrateSdk

/// The extensions a flow's transactions need for their origin, such as its authorizer, and whether the
/// transactions are signed. Together they decide the extension version a transaction is built as. The
/// builder fills in every other extension and drops any the version's pipeline does not list.
struct RequiredTransactionExtensions: Hashable {
    enum Signing: Hashable {
        case always
        case never
        case sometimes
    }

    /// The extensions apart from the signature.
    let extensions: [String]
    let signing: Signing

    /// The extensions the core chooses a version for: `extensions`, plus `VerifyMultiSignature` when any of
    /// the flow's transactions is signed, so the version can carry the signature.
    var supplied: [String] {
        signing == .never ? extensions : extensions + [Extrinsic.TransactionExtensionId.verifySignature]
    }

    /// A V4 transaction's only origin is its signature, so only a flow whose transactions are all signed
    /// can take V4.
    var takesV4: Bool {
        signing == .always
    }
}

extension RequiredTransactionExtensions {
    /// Coinage on People: an `AsCoinage` origin. Most calls are also signed; unloading a token is not.
    static let coinage = Self(extensions: ["AsCoinage"], signing: .sometimes)

    /// Installation registration on Asset Hub, signed by the data store account.
    static let installationRegistration = Self(extensions: [], signing: .always)

    /// PGAS claims on Asset Hub: an `AsPgas` origin.
    static let pgasClaim = Self(extensions: ["AsPgas"], signing: .never)

    /// Bulletin storage and notification slots on People: an `AsResources` origin.
    static let resources = Self(extensions: ["AsResources"], signing: .never)

    /// Statement store slots on People: an `AsResources` origin, which `RestrictOrigins` restricts when a
    /// slot changes holder.
    static let statementStore = Self(extensions: ["AsResources", "RestrictOrigins"], signing: .never)

    /// Durable transactions on People: Coinage's and the notification slots'.
    static let peopleDurable = Self(extensions: coinage.extensions + resources.extensions, signing: .sometimes)
}
