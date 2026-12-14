import CoreData
import Foundation
import Operation_iOS
import SubstrateSdk

// The form in which an earlier build stored the last message of a room preview: version byte 2, then the SCALE
// bytes of `Chat.RoomPreviewMessage`, with the native content of the message. The store now keeps the preview of
// the core under version byte 3, and reads this form only so that a room keeps its last message until its product
// declares a preview again.

extension Chat.RoomPreviewMessage {
    /// The version byte of the earlier stored form.
    static let legacyStoredVersion: UInt8 = 2

    /// The last message of an earlier stored preview, or nil for any other bytes.
    static func decodedIfLegacy(_ data: Data) -> Self? {
        guard data.first == legacyStoredVersion else {
            return nil
        }

        return decodedIfValid(Data(data.dropFirst()))
    }
}

// MARK: - SCALE forms

/// The host form of the last message: its content has the stored form of a message of the native chat.
extension Chat.RoomPreviewMessage: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        messageId = try String(scaleDecoder: scaleDecoder)
        status = try Chat.LocalMessage.Status.stored(scaleDecoder)
        timestamp = try UInt64(scaleDecoder: scaleDecoder)
        content = try Chat.LocalMessage.Content(scaleDecoder: scaleDecoder)
        relatedMessages = try [Chat.RelatedLocalMessage](scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try messageId.encode(scaleEncoder: scaleEncoder)
        try UInt8(clamping: status.rawValue).encode(scaleEncoder: scaleEncoder)
        try timestamp.encode(scaleEncoder: scaleEncoder)
        try content.encode(scaleEncoder: scaleEncoder)
        try relatedMessages.encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.RelatedLocalMessage: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        messageId = try String(scaleDecoder: scaleDecoder)
        status = try Chat.LocalMessage.Status.stored(scaleDecoder)
        timestamp = try UInt64(scaleDecoder: scaleDecoder)
        content = try Chat.LocalMessage.Content(scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try messageId.encode(scaleEncoder: scaleEncoder)
        try UInt8(clamping: status.rawValue).encode(scaleEncoder: scaleEncoder)
        try timestamp.encode(scaleEncoder: scaleEncoder)
        try content.encode(scaleEncoder: scaleEncoder)
    }
}

private extension Chat.LocalMessage.Status {
    static func stored(_ scaleDecoder: any ScaleDecoding) throws -> Self {
        guard let status = try Self(rawValue: Int16(UInt8(scaleDecoder: scaleDecoder))) else {
            throw ScaleCodingError.unexpectedDecodedValue
        }
        return status
    }
}
