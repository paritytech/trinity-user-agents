import Foundation
import FoundationExt

enum DeviceTransferSenderStep {
    case started(totalChanges: UInt32)
    case entities([Chat.DeviceSyncEntity], timePoint: UInt64)
    case roundClosed(timePoint: UInt64)
}

protocol DeviceTransferSenderSequencing {
    /// Pull-based: the next step is collected only when asked for, so a page waits for the previous one's acks.
    func entitySequence(from checkpoint: UInt64?) -> AsyncThrowingStream<DeviceTransferSenderStep, Error>
}

/// Rounds repeat from the previous round's end until one carries nothing. Within a round chat state comes first,
/// so chats exist before their messages, and seen marks and coinage state last, so they find their messages. NFT
/// data doesn't change during a transfer, so each connection sends it once, at the end of the first round.
final class DeviceTransferSenderSequencer {
    static let defaultMessagePageSize = 200

    private enum Phase {
        case starting
        case nextRound
        case chatState
        case messages(after: DeviceTransferMessageCursor?)
        case trailingState
        case closing
        case finished
    }

    private struct Round {
        let cutoff: UInt64?
        /// `nil` in the first round: every connection sends the whole chat and coinage state once.
        let stateSince: UInt64?
        /// `nil` for the first round, so a legacy message stamped ahead of this clock is still sent once.
        let modifiedUpTo: UInt64?
        let end: UInt64

        var timePoint: UInt64 { cutoff ?? 0 }
    }

    private let collector: DeviceTransferChangesCollecting
    private let nftCollector: DeviceTransferNftCollector
    private let dateProvider: any DateProviding
    private let messagePageSize: Int
    private let logger: LoggerProtocol

    private var phase = Phase.finished
    private var unsentNftEntities: [Chat.DeviceSyncEntity] = []
    private var round = Round(cutoff: nil, stateSince: nil, modifiedUpTo: nil, end: 0)
    private var itemCount = 0
    private var lastPageStamp: UInt64 = 0

    init(
        collector: DeviceTransferChangesCollecting,
        nftCollector: DeviceTransferNftCollector,
        dateProvider: any DateProviding,
        messagePageSize: Int = DeviceTransferSenderSequencer.defaultMessagePageSize,
        logger: LoggerProtocol
    ) {
        self.collector = collector
        self.nftCollector = nftCollector
        self.dateProvider = dateProvider
        self.messagePageSize = messagePageSize
        self.logger = logger
    }
}

extension DeviceTransferSenderSequencer: DeviceTransferSenderSequencing {
    func entitySequence(from checkpoint: UInt64?) -> AsyncThrowingStream<DeviceTransferSenderStep, Error> {
        round = Round(cutoff: checkpoint, stateSince: nil, modifiedUpTo: nil, end: 0)
        phase = .starting

        return AsyncThrowingStream { [self] in try await nextStep() }
    }
}

private extension DeviceTransferSenderSequencer {
    func nextStep() async throws -> DeviceTransferSenderStep? {
        while true {
            if let step = try await advance() {
                return step
            }

            if case .finished = phase {
                return nil
            }
        }
    }

    func advance() async throws -> DeviceTransferSenderStep? {
        switch phase {
        case .starting:
            return try await startFirstRound()
        case .nextRound:
            let end = await currentTimePoint()
            round = Round(cutoff: round.end, stateSince: round.end, modifiedUpTo: end, end: end)
            itemCount = 0
            lastPageStamp = 0
            phase = .chatState
            return nil
        case .chatState:
            phase = .messages(after: nil)
            return try await entitiesStep(collector.collectChatStateEntities(since: round.stateSince))
        case let .messages(cursor):
            return try await messagesStep(after: cursor)
        case .trailingState:
            phase = .closing
            return try await trailingStateStep()
        case .closing:
            logger.debug("Device transfer round up to \(round.end) carried \(itemCount) item(s)")
            phase = itemCount > 0 ? .nextRound : .finished
            // The first round has no upper bound, so a page can be stamped past the round's end.
            return .roundClosed(timePoint: max(round.end, lastPageStamp))
        case .finished:
            return nil
        }
    }

    func startFirstRound() async throws -> DeviceTransferSenderStep {
        round = await Round(cutoff: round.cutoff, stateSince: nil, modifiedUpTo: nil, end: currentTimePoint())
        itemCount = 0
        lastPageStamp = 0
        phase = .chatState
        unsentNftEntities = await nftCollector.collectEntities()

        let total = try await collector.countChatStateItems(since: nil)
            + collector.countMessages(since: round.cutoff, modifiedUpTo: round.modifiedUpTo)
            + collector.countTrailingStateItems(since: nil)
            + unsentNftEntities.reduce(0) { $0 + $1.itemCount }

        return .started(totalChanges: UInt32(clamping: total))
    }

    func messagesStep(after cursor: DeviceTransferMessageCursor?) async throws -> DeviceTransferSenderStep? {
        let page = try await collector.collectMessagePage(
            since: round.cutoff,
            modifiedUpTo: round.modifiedUpTo,
            after: cursor,
            limit: messagePageSize
        )

        phase = page.nextCursor.map { .messages(after: $0) } ?? .trailingState

        guard !page.messages.isEmpty else { return nil }

        // Pages come in modification order, so the last row's time is the point the receiver resumes from;
        // legacy rows (modifiedAt 0) sort first and carry the round's cutoff instead.
        lastPageStamp = max(round.timePoint, page.lastModifiedAt ?? 0)
        itemCount += page.messages.count
        return .entities([.messages(page.messages)], timePoint: lastPageStamp)
    }

    func trailingStateStep() async throws -> DeviceTransferSenderStep? {
        let trailingState = try await collector.collectTrailingStateEntities(since: round.stateSince)
        let step = entitiesStep(trailingState + unsentNftEntities)
        unsentNftEntities = []
        return step
    }

    func entitiesStep(_ entities: [Chat.DeviceSyncEntity]) -> DeviceTransferSenderStep? {
        guard !entities.isEmpty else { return nil }

        itemCount += entities.reduce(0) { $0 + $1.itemCount }
        return .entities(entities, timePoint: round.timePoint)
    }

    func currentTimePoint() async -> UInt64 {
        await dateProvider.read().toChatTimestamp()
    }
}
