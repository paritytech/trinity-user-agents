import Foundation
import Operation_iOS
import Foundation_iOS
import CoreData
import SubstrateSdk

final class ReplaceIncomingChatRequestMapper {
    var entityIdentifierFieldName: String {
        #keyPath(CoreDataEntity.identifier)
    }

    typealias DataProviderModel = ChatRequest.ReplaceIncoming
    typealias CoreDataEntity = CDChatRequest
}

extension ReplaceIncomingChatRequestMapper: CoreDataMapperProtocol {
    enum MappingError: Error {
        case existingRequest
        case noContact
        case notReplaceable
    }

    func transform(entity _: CoreDataEntity) throws -> DataProviderModel {
        throw CoreDataMapperError.unsupported
    }

    func populate(
        entity: CoreDataEntity,
        from model: DataProviderModel,
        using context: NSManagedObjectContext
    ) throws {
        guard entity.identifier == nil else {
            throw MappingError.existingRequest
        }

        let contact: CDChatContact? = try context.first(for: .contact(for: model.remoteRequest.peerAccountId))

        guard let contact else {
            throw MappingError.noContact
        }

        let storedRequest = try pendingRequest(of: contact)

        guard model.remoteRequest.message.timestamp > UInt64(bitPattern: storedRequest.timestamp) else {
            // Stored as cancelled so a later replay of the same statement is ignored instead of auto-accepted.
            try populateRequest(entity, from: model.remoteRequest, status: .incoming(.cancelled), using: context)
            return
        }

        retire(storedRequest, using: context)
        try populateRequest(entity, from: model.remoteRequest, status: .incoming(.new), using: context)

        let versionedContent = model.remoteRequest.message.content
        let pushToken = versionedContent.ensureV1().pushToken
        contact.pushToken = pushToken?.token
        contact.pushPlatform = pushToken?.pushType.platform.rawValue

        // Do NOT store peer devices yet — keep devices=[] so the session stays
        // identity-level during the handshake. Devices will be stored after
        // multiChatAccepted is exchanged.

        contact.chatRequest = entity

        let message = try context.setupIncomingRequestMessage(model: model.remoteRequest)
        entity.message = message
        try context.setupIncomingRequestPeerDeviceState(model: model.remoteRequest)
        entity.touchParent()
    }
}

private extension ReplaceIncomingChatRequestMapper {
    func pendingRequest(of contact: CDChatContact) throws -> CDChatRequest {
        guard
            !contact.isBlocked,
            let request = contact.chatRequest,
            request.status == Chat.RequestStatus.incoming(.new).rawValue
        else {
            throw MappingError.notReplaceable
        }

        return request
    }

    func populateRequest(
        _ entity: CoreDataEntity,
        from remoteRequest: ChatRequest.ValidatedRemoteModel,
        status: Chat.RequestStatus,
        using context: NSManagedObjectContext
    ) throws {
        try ChatRequestMapper().populate(
            entity: entity,
            from: .init(
                requestId: remoteRequest.requestId,
                contactAccountId: remoteRequest.peerAccountId,
                timestamp: remoteRequest.message.timestamp,
                status: status,
                message: nil
            ),
            using: context
        )
    }

    /// A pending request left behind would still read as new: its invite stays unread, and a cancel
    /// for it would delete the contact that now holds the newer request.
    func retire(_ request: CDChatRequest, using context: NSManagedObjectContext) {
        request.status = Chat.RequestStatus.incoming(.cancelled).rawValue

        if let message = request.message {
            context.delete(message)
        }
    }
}

extension ChatRequest.ReplaceIncoming: Identifiable {
    var identifier: String {
        remoteRequest.message.messageId
    }
}
