import Foundation

extension Chat.Contact.Own {
    static func main(tld: String = TrUAPIBundledStack.tld) throws -> Chat.Contact.Own {
        try Chat.Contact.Own(
            signKeyId: WalletDerivationPath.main(for: tld),
            encryptionKeyId: ChatEncryptionDomain.mainChat.rawValue
        )
    }

    static func sso(tld: String = TrUAPIBundledStack.tld) throws -> Chat.Contact.Own {
        try Chat.Contact.Own(
            signKeyId: WalletDerivationPath.main(for: tld),
            encryptionKeyId: ChatEncryptionDomain.sso.rawValue
        )
    }

    static func allPossibleIds(tld: String = TrUAPIBundledStack.tld) throws -> Set<Chat.Contact.Own> {
        try [
            main(tld: tld),
            sso(tld: tld)
        ]
    }
}
