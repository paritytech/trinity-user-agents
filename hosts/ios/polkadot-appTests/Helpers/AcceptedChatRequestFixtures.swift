@testable import polkadot_app
import CoreData
import Foundation
import SubstrateSdk

extension Chat.VersionedRequestContent {
    static func welcome(_ text: String) -> Chat.VersionedRequestContent {
        .v1(Chat.RequestContentV1(
            pushToken: nil,
            welcomeMessage: ChatRemoteMessageContent.RichText(text: text, attachments: nil)
        ))
    }

    static func v2Welcome(_ text: String, peer: AccountId) -> Chat.VersionedRequestContent {
        .v2(Chat.RequestContentV2(
            identityProof: Chat.IdentityProof(identityAccountId: peer, proof: Data(repeating: 9, count: 32)),
            deviceEncPubKey: Data(repeating: 3, count: 32),
            pushToken: nil,
            welcomeMessage: ChatRemoteMessageContent.RichText(text: text, attachments: nil)
        ))
    }
}

/// Rows as the accept mappers leave them: unlinked from the contact, message kept. The peer's chat must exist.
extension NSManagedObjectContext {
    func insertAcceptedIncomingRequest(
        _ requestId: String,
        content: Chat.VersionedRequestContent,
        peer: AccountId,
        order: Int64? = nil
    ) throws {
        let remote = ChatRequest.ValidatedRemoteModel(
            message: Chat.RequestMessage(messageId: requestId, timestamp: 1_000, content: content),
            peerAccountId: peer,
            peerStatementAccountId: Data(repeating: 8, count: 32)
        )
        let message = try setupIncomingRequestMessage(model: remote)
        if let order { message.order = order }
        try insertAcceptedRequestRow(requestId, peer: peer, status: .incoming(.accepted), message: message)
    }

    /// An accepted outgoing request keeps its raw pending status; acceptance is derived from the contact link.
    func insertAcceptedOutgoingRequest(
        _ requestId: String,
        content: Chat.VersionedRequestContent,
        peer: AccountId,
        order: Int64? = nil
    ) throws {
        let requestMessage = Chat.RequestMessage(messageId: requestId, timestamp: 1_000, content: content)
        let message = try setupOutgoingRequestMessage(requestMessage, peerAccountId: peer)
        message.status = Chat.LocalMessage.Status.outgoing(.delivered).rawValue
        if let order { message.order = order }
        try insertAcceptedRequestRow(requestId, peer: peer, status: .outgoing(.pending), message: message)
    }
}

private extension NSManagedObjectContext {
    func insertAcceptedRequestRow(
        _ requestId: String,
        peer: AccountId,
        status: Chat.RequestStatus,
        message: CDChatMessage
    ) throws {
        let request = try insertNew(CDChatRequest.self)
        request.identifier = requestId
        request.contactId = peer.toHex()
        request.timestamp = 1_000
        request.status = status.rawValue
        request.message = message
        request.markModified()
    }
}
