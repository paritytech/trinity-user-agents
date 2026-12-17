import Foundation
import Products
import TrUAPIHost

extension Chat.Contact.Own {
    static func main(stack: Stack? = TrUAPIBundledStack.opened) throws -> Chat.Contact.Own {
        try Chat.Contact.Own(
            signKeyId: WalletDerivationPath.main(in: stack.orNotOpened()),
            encryptionKeyId: ChatEncryptionDomain.mainChat.rawValue
        )
    }

    static func sso(stack: Stack? = TrUAPIBundledStack.opened) throws -> Chat.Contact.Own {
        try Chat.Contact.Own(
            signKeyId: WalletDerivationPath.main(in: stack.orNotOpened()),
            encryptionKeyId: ChatEncryptionDomain.sso.rawValue
        )
    }

    static func allPossibleIds(
        stack: Stack? = TrUAPIBundledStack.opened
    ) throws -> Set<Chat.Contact.Own> {
        try [
            main(stack: stack),
            sso(stack: stack)
        ]
    }
}
