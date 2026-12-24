import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import SubstrateSdkExt

protocol DeviceSyncChatStateCollecting {
    /// Block state, chat requests and contact devices: everything on a full collection (`cutoff == nil`), otherwise
    /// what was modified after `cutoff`. Pending outgoing requests come first, since applying them creates their
    /// contacts; contact devices come last, once their contacts exist.
    func collect(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity]
    /// Rows `collect` reads; a row it can't map isn't sent, so this can be slightly higher.
    func count(after cutoff: Date?) async throws -> Int
    /// Per-chat seen marks, sent after the messages of the same update so the receiver can resolve them.
    func collectSeenStates(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity]
    func countSeenStates(after cutoff: Date?) async throws -> Int
}

struct DeviceSyncChatStateCollector {
    let databaseService: CoreDataServiceProtocol
}

extension DeviceSyncChatStateCollector: DeviceSyncChatStateCollecting {
    func collect(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        try await databaseService.performRead { context in
            let outgoing = try Self.collectOutgoingRequests(after: cutoff, in: context)
            let blockStates = try Self.collectBlockStates(after: cutoff, in: context)
            let incoming = try Self.collectIncomingRequests(after: cutoff, in: context)
            let devices = try Self.collectContactDevices(after: cutoff, in: context)

            return [
                outgoing.added.isEmpty ? nil : .outgoingRequestsAdded(outgoing.added),
                blockStates.isEmpty ? nil : .chatsBlocked(blockStates),
                incoming.isEmpty ? nil : .incomingRequestsAdded(incoming),
                outgoing.updated.isEmpty ? nil : .outgoingRequestsStatusUpdated(outgoing.updated),
                devices.isEmpty ? nil : .contactDevicesChanged(devices)
            ].compactMap { $0 }
        }
    }

    func count(after cutoff: Date?) async throws -> Int {
        try await databaseService.performRead { context in
            let blockStates = Self.request(CDChatContact.self, matching: Self.blockStatesPredicate(after: cutoff))
            let incoming = Self.request(CDChatRequest.self, matching: Self.incomingPredicate(after: cutoff))
            let outgoing = Self.request(CDChatRequest.self, matching: Self.outgoingPredicate(after: cutoff))
            let devices = Self.request(CDContactDevice.self, matching: Self.contactDevicesPredicate(after: cutoff))

            return try context.count(for: blockStates) + context.count(for: incoming) + context.count(for: outgoing)
                + context.count(for: devices)
        }
    }
}

private extension DeviceSyncChatStateCollector {
    static func collectBlockStates(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncChatBlockState] {
        let contacts = try fetch(CDChatContact.self, matching: blockStatesPredicate(after: cutoff), in: context)

        return contacts.compactMap { contact in
            guard let accountId = try? contact.identifier?.fromHex() else { return nil }
            return Chat.DeviceSyncChatBlockState(chatId: .contact(accountId: accountId), blocked: contact.isBlocked)
        }
    }

    static func collectContactDevices(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncContactDeviceChange] {
        try fetch(CDContactDevice.self, matching: contactDevicesPredicate(after: cutoff), in: context)
            .compactMap { row in
                guard
                    let accountId = try? row.contact?.identifier?.fromHex(),
                    let statementAccountId = row.statementAccountId,
                    let encryptionPublicKey = row.encryptionPublicKey,
                    let status = Chat.ContactDeviceStatus(rawValue: row.status)
                else {
                    return nil
                }

                return Chat.DeviceSyncContactDeviceChange(
                    chatId: .contact(accountId: accountId),
                    device: Chat.PeerDevice(
                        statementAccountId: statementAccountId,
                        encryptionPublicKey: encryptionPublicKey
                    ),
                    status: status,
                    changedAt: UInt64(bitPattern: row.changedAt)
                )
            }
    }

    static func collectIncomingRequests(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> [Chat.DeviceSyncIncomingChatRequest] {
        // Sent whole even when only the status changed: the receiver may not have the request yet, and a row
        // without its peer would break discovery's lookup by request id.
        try fetch(CDChatRequest.self, matching: incomingPredicate(after: cutoff), in: context)
            .compactMap { try makeIncomingRequest(from: $0) }
    }

    static func collectOutgoingRequests(
        after cutoff: Date?,
        in context: NSManagedObjectContext
    ) throws -> (added: [Chat.DeviceSyncOutgoingChatRequest], updated: [Chat.DeviceSyncOutgoingRequestStatusUpdate]) {
        var added: [Chat.DeviceSyncOutgoingChatRequest] = []
        var updated: [Chat.DeviceSyncOutgoingRequestStatusUpdate] = []

        for request in try fetch(CDChatRequest.self, matching: outgoingPredicate(after: cutoff), in: context) {
            guard let requestId = request.identifier else { continue }
            let status = try request.outgoingWireStatus(in: context)

            switch status {
            case .pending,
                 .accepted:
                if let outgoing = try makeOutgoingRequest(from: request, status: status) {
                    added.append(outgoing)
                }
            case .cancelled where cutoff != nil:
                updated.append(Chat.DeviceSyncOutgoingRequestStatusUpdate(requestId: requestId, status: status))
            case .cancelled:
                break
            }
        }

        return (added, updated)
    }

    static func makeIncomingRequest(from request: CDChatRequest) throws -> Chat.DeviceSyncIncomingChatRequest? {
        guard
            let requestId = request.identifier,
            let peer = try? request.contactId?.fromHex(),
            let status = request.incomingWireStatus
        else {
            return nil
        }

        return try Chat.DeviceSyncIncomingChatRequest(
            requestId: requestId,
            peer: peer,
            timestamp: UInt64(bitPattern: request.timestamp),
            status: status,
            content: request.message?.requestContent(),
            order: request.message.map { UInt64(bitPattern: $0.order) } ?? 0
        )
    }

    static func makeOutgoingRequest(
        from request: CDChatRequest,
        status: Chat.DeviceSyncOutgoingRequestStatus
    ) throws -> Chat.DeviceSyncOutgoingChatRequest? {
        guard
            let requestId = request.identifier,
            let peer = try? request.contactId?.fromHex(),
            let message = request.message,
            let content = try message.requestContent()
        else {
            return nil
        }

        return Chat.DeviceSyncOutgoingChatRequest(
            requestId: requestId,
            peer: peer,
            timestamp: UInt64(bitPattern: request.timestamp),
            status: status,
            content: content,
            order: UInt64(bitPattern: message.order)
        )
    }

    static func blockStatesPredicate(after cutoff: Date?) -> NSPredicate {
        cutoff.map { modified(atOrAfter: $0) } ?? .blockedContacts()
    }

    static func incomingPredicate(after cutoff: Date?) -> NSPredicate {
        let decided = NSPredicate(
            format: "%K IN %@",
            #keyPath(CDChatRequest.status),
            [Chat.RequestStatus.incoming(.accepted).rawValue, Chat.RequestStatus.incoming(.declined).rawValue]
        )
        return cutoff.map { NSCompoundPredicate(andPredicateWithSubpredicates: [decided, modified(atOrAfter: $0)]) }
            ?? decided
    }

    static func outgoingPredicate(after cutoff: Date?) -> NSPredicate {
        let outgoing = NSPredicate(
            format: "%K == %d",
            #keyPath(CDChatRequest.status),
            Chat.RequestStatus.outgoing(.pending).rawValue
        )
        return cutoff.map { NSCompoundPredicate(andPredicateWithSubpredicates: [outgoing, modified(atOrAfter: $0)]) }
            ?? outgoing
    }

    static func contactDevicesPredicate(after cutoff: Date?) -> NSPredicate {
        let accepted = NSPredicate(
            format: "%K != nil AND %K == nil",
            #keyPath(CDContactDevice.contact),
            #keyPath(CDContactDevice.contact.chatRequest)
        )
        return cutoff.map { NSCompoundPredicate(andPredicateWithSubpredicates: [accepted, modified(atOrAfter: $0)]) }
            ?? accepted
    }

    /// Inclusive like every sync cutoff: a row stamped in the cutoff's millisecond is re-sent, never lost.
    static func modified(atOrAfter date: Date) -> NSPredicate {
        NSPredicate(format: "modifiedAt >= %@", date as NSDate)
    }
}

extension DeviceSyncChatStateCollector {
    static func fetch<Entity: NSManagedObject>(
        _ type: Entity.Type,
        matching predicate: NSPredicate,
        in context: NSManagedObjectContext
    ) throws -> [Entity] {
        try context.fetch(request(type, matching: predicate))
    }

    static func request<Entity: NSManagedObject>(
        _: Entity.Type,
        matching predicate: NSPredicate
    ) -> NSFetchRequest<Entity> {
        let request = NSFetchRequest<Entity>(entityName: String(describing: Entity.self))
        request.predicate = predicate
        return request
    }
}

private extension CDChatRequest {
    var incomingWireStatus: Chat.DeviceSyncIncomingRequestStatus? {
        switch Chat.RequestStatus(rawValue: status) {
        case .incoming(.new): .pending
        case .incoming(.accepted): .accepted
        case .incoming(.declined): .declined
        // Cancellation doesn't travel yet; a cancelled row is skipped like an unknown status.
        case .incoming(.cancelled),
             .outgoing,
             nil: nil
        }
    }

    /// Outgoing requests keep status 5 for good; what happened to them shows on the contact.
    func outgoingWireStatus(in context: NSManagedObjectContext) throws -> Chat.DeviceSyncOutgoingRequestStatus {
        if contact?.chatRequest == self {
            return .pending
        }

        guard let peer = try? contactId?.fromHex() else { return .cancelled }
        let peerContact: CDChatContact? = try context.first(for: .contact(for: peer))
        return peerContact == nil ? .cancelled : .accepted
    }
}

private extension CDChatMessage {
    func requestContent() throws -> Chat.VersionedRequestContent? {
        let localMessage = try ChatMessageEntityMapper().transform(entity: self)
        return Chat.RequestMessage(localMessage: localMessage)?.content
    }
}
