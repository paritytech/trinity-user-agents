import Foundation
import Coinage
import Individuality
import SubstrateSdk
import TrUAPIHost

/// The extensions a flow's transactions need for their origin, such as its authorizer, and whether the
/// transactions are signed. The TrUAPI core decides from both which extension version a transaction is built as.
/// The builder fills in every other extension and drops any the version's pipeline does not list.
struct RequiredTransactionExtensions: Hashable {
    /// The extensions apart from the signature.
    let extensions: [String]
    let signing: TransactionSigning
}

extension RequiredTransactionExtensions {
    /// Coinage on People: an `AsCoinage` origin. Most calls are also signed; unloading a token is not.
    static let coinage = Self(extensions: [Extrinsic.TransactionExtensionId.asCoinage], signing: .sometimes)

    /// Installation registration on Asset Hub, signed by the data store account.
    static let installationRegistration = Self(extensions: [], signing: .always)

    /// PGAS claims on Asset Hub: an `AsPgas` origin.
    static let pgasClaim = Self(extensions: [Extrinsic.TransactionExtensionId.asPgas], signing: .never)

    /// Bulletin storage and notification slots on People: an `AsResources` origin.
    static let resources = Self(extensions: [Extrinsic.TransactionExtensionId.asResources], signing: .never)

    /// Statement store slots on People: an `AsResources` origin, which `RestrictOrigins` restricts when a
    /// slot changes holder.
    static let statementStore = Self(
        extensions: [Extrinsic.TransactionExtensionId.asResources, Extrinsic.TransactionExtensionId.restrictOrigins],
        signing: .never
    )

    /// Durable transactions on People: Coinage's and the notification slots'.
    static let peopleDurable = Self(extensions: coinage.extensions + resources.extensions, signing: .sometimes)
}
