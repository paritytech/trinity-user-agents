import Foundation
import SubstrateSdk

extension Chat {
    /// A message named by id; `timestamp` lets a receiver that lacks the row resolve the mark by time.
    struct DeviceSyncSeenMark: Equatable {
        let messageId: String
        let timestamp: UInt64
    }

    /// `peerSeen`: the newest of our posted messages the peer has seen. `sentSeen`: the newest incoming message we
    /// acknowledged with a seen receipt.
    struct DeviceSyncChatSeenState: Equatable {
        let chatId: DeviceSyncChatId
        let peerSeen: DeviceSyncSeenMark?
        let sentSeen: DeviceSyncSeenMark?
    }
}

// MARK: - ScaleCodable

extension Chat.DeviceSyncSeenMark: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        messageId = try String(scaleDecoder: scaleDecoder)
        timestamp = try UInt64(scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try messageId.encode(scaleEncoder: scaleEncoder)
        try timestamp.encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.DeviceSyncChatSeenState: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        chatId = try Chat.DeviceSyncChatId(scaleDecoder: scaleDecoder)
        peerSeen = try ScaleOption<Chat.DeviceSyncSeenMark>(scaleDecoder: scaleDecoder).value
        sentSeen = try ScaleOption<Chat.DeviceSyncSeenMark>(scaleDecoder: scaleDecoder).value
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try chatId.encode(scaleEncoder: scaleEncoder)
        try ScaleOption(value: peerSeen).encode(scaleEncoder: scaleEncoder)
        try ScaleOption(value: sentSeen).encode(scaleEncoder: scaleEncoder)
    }
}
