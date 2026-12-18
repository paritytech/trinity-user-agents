import CoreData
import Foundation
import TrUAPIHost

/// Core Data keeps every edit as its own row: `.edited` content naming the edited message, linked to that
/// message and its other edits through `relatedMessages`. The chat draws the text of the edit with the latest
/// timestamp, the chat list reads it through the links, and the history sheet lists the edits newest first.
///
/// The store keeps an edited message the way it keeps any edit: the latest text, its edit time, and the one
/// revision that edit replaced, with the edit time it had. Older revisions are not imported, so the history
/// sheet of an imported message shows its last two texts.
extension LegacyProductRoomImporter {
    struct LegacyEdit {
        let messageId: String
        let text: String
        let timestamp: UInt64
    }

    struct EditedState {
        let body: ChatMessageBody
        let editedAt: UInt64?
        let revision: NativeChatRevision?
    }

    static func isEdit(_ entity: CDChatMessage) -> Bool {
        entity.contentType == Int16(Chat.LocalMessage.Content.ContentType.edited.rawValue)
    }

    /// The edits of each message, oldest first. Only the user's plain text edits exist in a product room.
    static func editsByMessage(in rows: [CDChatMessage]) throws -> [String: [LegacyEdit]] {
        var edits: [String: [LegacyEdit]] = [:]
        for row in rows where isEdit(row) {
            guard let editId = row.messageId, !editId.isEmpty else {
                throw UnsupportedRoomError(reason: "edit has no id")
            }
            let content: Chat.LocalMessage.Content
            do {
                content = try ChatMessageEntityMapper.getContent(from: row)
            } catch {
                throw UnsupportedRoomError(reason: "edit \(editId) does not decode: \(error)")
            }
            guard case let .edited(edit) = content else {
                throw UnsupportedRoomError(reason: "edit \(editId) has no edited content")
            }
            guard Chat.LocalMessage.Origin(rawType: row.originType, rawKey: row.originKey) == .user else {
                throw UnsupportedRoomError(reason: "edit \(editId) was not made by the user")
            }
            guard edit.newContent.attachments?.isEmpty ?? true, let text = edit.newContent.text else {
                throw UnsupportedRoomError(reason: "edit \(editId) is not plain text")
            }
            guard row.timestamp >= 0 else {
                throw UnsupportedRoomError(reason: "edit \(editId) has a negative time")
            }
            edits[edit.messageId, default: []].append(
                LegacyEdit(messageId: editId, text: text, timestamp: UInt64(row.timestamp))
            )
        }
        return edits.mapValues { $0.sorted { $0.timestamp < $1.timestamp } }
    }

    /// The chat reads edits from their rows and the chat list through `relatedMessages`. Every edit must
    /// edit a message of the room, and the links must name exactly its edits, so both views agree.
    static func checkEditLinks(of rows: [CDChatMessage], edits: [String: [LegacyEdit]]) throws {
        let messageIds = Set(rows.filter { !isEdit($0) && !isReaction($0) }.compactMap(\.messageId))
        if let target = edits.keys.sorted().first(where: { !messageIds.contains($0) }) {
            throw UnsupportedRoomError(reason: "an edit targets \(target), which is not a message of the room")
        }
        for row in rows where !isEdit(row) {
            let linked = Set(((row.relatedMessages as? Set<CDChatMessage>) ?? []).compactMap(\.messageId))
            let expected = Set((row.messageId.flatMap { edits[$0] } ?? []).map(\.messageId))
            guard linked == expected else {
                throw UnsupportedRoomError(reason: "message \(row.messageId ?? "") is linked to rows other than its edits")
            }
        }
    }

    /// The body, edit mark and revision the store keeps after the same edits.
    static func editedState(
        original: ChatMessageBody,
        edits: [LegacyEdit],
        messageId: String,
        isUserText: Bool
    ) throws -> EditedState {
        guard let latest = edits.last else {
            return EditedState(body: original, editedAt: nil, revision: nil)
        }
        guard isUserText else {
            throw UnsupportedRoomError(reason: "message \(messageId) has edits but is not the user's text")
        }
        // Equal times leave the native views without one order, so the kept texts must not depend on it.
        for kept in edits.suffix(2) {
            let texts = Set(edits.filter { $0.timestamp == kept.timestamp }.map(\.text))
            guard texts.count == 1 else {
                throw UnsupportedRoomError(reason: "message \(messageId) has different edits at one time")
            }
        }
        let previous = edits.dropLast().last
        let revision = NativeChatRevision(
            body: previous.map { .text(text: $0.text) } ?? original,
            editedAt: previous?.timestamp
        )
        return EditedState(body: .text(text: latest.text), editedAt: latest.timestamp, revision: revision)
    }
}
