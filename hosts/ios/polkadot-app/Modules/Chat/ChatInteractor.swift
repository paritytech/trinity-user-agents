import Coinage
import UIKit
import os
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import Foundation_iOS

final class ChatInteractor {
    private struct ReactionToggle: Sendable {
        let messageId: String
        let emoji: String
    }

    weak var presenter: ChatInteractorOutputProtocol?

    private let chatId: Chat.Id
    let engine: ChatEngineProtocol
    private let reclaimCoinsService: any ReclaimCoinsServicing
    private let logger: LoggerProtocol
    private let usernameStorage: UsernameStoring
    private let permissionsService: CallPermissionsServicing

    private var messagesTask: Task<Void, Never>?
    private var metadataTask: Task<Void, Never>?
    private var footerTask: Task<Void, Never>?
    private var refusalsTask: Task<Void, Never>?
    private let observation = ChatScreenObservation()
    private var lastMetadata: MessageListMetadata?
    /// Taps are queued in tap order and run one at a time, each reading the row the previous one stored.
    private let reactionToggles = CommandQueue<ReactionToggle>()
    private let state = ChatInteractorState()
    private let feedPolicy = OSAllocatedUnfairLock(initialState: ChatFeedPolicy())
    private let isPeerLeft = OSAllocatedUnfairLock(initialState: false)

    private let notificationsCleaner: any PushNotificationsCleaning

    private weak var foregroundVisibilityReporter: PushForegroundVisibilityReporting?

    init(
        chatId: Chat.Id,
        engine: ChatEngineProtocol,
        reclaimCoinsService: any ReclaimCoinsServicing,
        usernameStorage: UsernameStoring = UsernameStorage(),
        permissionsService: CallPermissionsServicing = CallPermissionsService(),
        logger: LoggerProtocol = Logger.shared,
        foregroundVisibilityReporter: PushForegroundVisibilityReporting?,
        notificationsCleaner: any PushNotificationsCleaning
    ) {
        self.chatId = chatId
        self.engine = engine
        self.reclaimCoinsService = reclaimCoinsService
        self.usernameStorage = usernameStorage
        self.permissionsService = permissionsService
        self.logger = logger
        self.foregroundVisibilityReporter = foregroundVisibilityReporter
        self.notificationsCleaner = notificationsCleaner
        reactionToggles.start { [weak self] toggle in
            await self?.performReactionToggle(messageId: toggle.messageId, emoji: toggle.emoji)
        }
    }

    deinit {
        messagesTask?.cancel()
        metadataTask?.cancel()
        footerTask?.cancel()
        refusalsTask?.cancel()
        reactionToggles.stop()
    }
}

private extension ChatInteractor {
    func subscribeMetadata() {
        metadataTask = Task { @MainActor [weak self, logger, engine, usernameStorage] in
            guard !Task.isCancelled else { return }
            guard let currentUsername = usernameStorage.username?.value else {
                logger.error("Unexpected missing username")
                return
            }

            do {
                let metadataStream = engine.chatMetadataStream()
                for try await chatMetadata in metadataStream {
                    guard !Task.isCancelled else { return }
                    if let chatMetadata {
                        let isIncomingRequest = chatMetadata.peerMetadata.input == .incomingRequest
                        self?.feedPolicy.withLock { $0.isIncomingRequest = isIncomingRequest }
                        self?.isPeerLeft.withLock { $0 = chatMetadata.peerMetadata.input == .peerLeft }
                        let metadata = MessageListMetadata(chatMetadata: chatMetadata, myUsername: currentUsername)
                        self?.lastMetadata = metadata
                        self?.presenter?.didReceive(metadata: metadata)
                    } else if let lastMetadata = self?.lastMetadata {
                        await self?.handleChatRemoval(lastMetadata: lastMetadata)
                        break
                    }
                }
            } catch {
                logger.error("Peer metadata stream failed: \(error)")
            }

            logger.debug("Peer metadata stream ended")
        }
    }

    func subscribeFooter() {
        footerTask = Task { [weak self] in
            do {
                guard let footerSeq = try await self?.engine.footerStream() else {
                    return
                }

                for try await footer in footerSeq {
                    guard !Task.isCancelled else { return }
                    await self?.presenter?.didReceiveFooter(footer)
                }
            } catch {
                self?.logger.error("Unexpected footer error: \(error)")
            }
        }
    }

    /// Only while the room is on screen: a refusal made meanwhile shows as the failed message or the undone
    /// change, never as a late notice.
    func subscribeRefusals() {
        guard let notices = engine.refusalNotices() else { return }
        refusalsTask = Task { [weak self] in
            for await notice in notices {
                guard !Task.isCancelled else { return }
                await self?.presenter?.didReceiveRefusal(notice)
            }
        }
    }

    func subscribeMessages() {
        messagesTask = Task { [weak self] in
            do {
                guard let messageSeq = try await self?.engine.subscribe() else {
                    return
                }

                for try await feed in messageSeq {
                    guard !Task.isCancelled else { return }
                    let hadMessages = await self?.state.model?.allMessages.isEmpty == false

                    guard let model = await self?.state.onMessagesUpdate(
                        feed.messages,
                        paging: feed.paging,
                        failedSends: feed.failedSends,
                        replyPreviews: feed.replyPreviews,
                        keptByProduct: feed.keptByProduct,
                        isReady: feed.isReady,
                        unseenReactionTargets: feed.unseenReactionTargets
                    ) else {
                        return
                    }

                    let isAllowed = self?.feedPolicy.withLock { $0.allows(model, hadMessages: hadMessages) } ?? true
                    guard isAllowed, !Task.isCancelled else { continue }

                    await self?.presenter?.didReceive(listModel: model)
                }
            } catch {
                self?.logger.error("Can't update due to error: \(error)")
            }
        }
    }

    @MainActor func handleChatRemoval(lastMetadata: MessageListMetadata) async {
        feedPolicy.withLock { $0.isFrozen = true }
        messagesTask?.cancel()

        let reason = await engine.removalReason()
        guard !Task.isCancelled else { return }
        switch reason {
        case .requestCancelled:
            presenter?.didReceive(metadata: lastMetadata.withCancelledRequest())
        case .other:
            presenter?.didRemoveChat()
        }
    }
}

extension ChatInteractor: ChatInteractorInputProtocol {
    @MainActor func setup() {
        observation.bind(foreground: UIApplication.shared.applicationState != .background) { [weak self] active in
            guard let self else { return }
            if active {
                subscribeMetadata()
                subscribeMessages()
                subscribeFooter()
                subscribeRefusals()
            } else {
                metadataTask?.cancel()
                messagesTask?.cancel()
                footerTask?.cancel()
                refusalsTask?.cancel()
                metadataTask = nil
                messagesTask = nil
                footerTask = nil
                refusalsTask = nil
            }
        }
    }

    func isMicrophoneDenied() -> Bool {
        permissionsService.isMicrophoneDenied
    }

    func send(
        text: String?,
        attachments: [ProcessedAttachment]?,
        replyToMessageId: String?
    ) {
        Task {
            guard !isPeerLeft.withLock({ $0 }) else {
                await presenter?.didFailSendToLeftChat()
                return
            }

            do {
                let content: Chat.LocalMessage.Content
                // map empty "" messages to nil
                let text = text.flatMap { $0.isEmpty ? nil : $0 }

                // TODO: Add support for attachments in reply and edit in the separate task
                if let replyToMessageId {
                    let richTextContent = ChatRemoteMessageContent.RichText(
                        text: text,
                        attachments: nil
                    )
                    let replyContent = Chat.RemoteMessageContentV1.MessageContent.ReplyContent(
                        messageId: replyToMessageId,
                        ownContent: richTextContent
                    )
                    content = .reply(replyContent)
                } else {
                    let messageAttachments = attachments?.map { $0.toMessageAttachment() }

                    if let messageAttachments, !messageAttachments.isEmpty {
                        let richTextContent = Chat.LocalMessage.Content.RichText(
                            text: text,
                            attachments: messageAttachments
                        )

                        content = .richText(richTextContent)
                    } else {
                        content = .text(text ?? "")
                    }
                }

                try await self.engine.sendUserMessage(with: content)
            } catch ProductRoomStoreError.unknownMessage where replyToMessageId != nil {
                await presenter?.didFailSendForUnavailableQuote(text: text ?? "")
            } catch let error as ProductRoomStoreError where error.keptNothingOfUserWrite {
                await presenter?.didFailSendBeforeStored(text: text ?? "", replyToMessageId: replyToMessageId)
            } catch {
                self.logger.error("\(error)")
            }
        }
    }

    func notifyViewAppeared() {
        observation.setVisible(true)
        updateForegroundVisibility(isVisible: true)
    }

    func notifyViewDisappeared() {
        observation.setVisible(false)
        updateForegroundVisibility(isVisible: false)
    }

    func readMessages(_ identifiers: [Chat.MessageId], visible: Bool) {
        Task { [engine, notificationsCleaner] in
            do {
                let messageIdsToMark = await self.state.markAsSeen(
                    messageIds: identifiers,
                    shown: visible,
                    seenPerMessage: engine.reportsSeenPerMessage
                )
                let targets = visible ? await self.state.reactionTargets(in: identifiers) : []
                guard !messageIdsToMark.isEmpty || !targets.isEmpty else { return }
                try await engine.markAsSeen(messageIds: messageIdsToMark, reactionMessageIds: targets)
                guard !messageIdsToMark.isEmpty else { return }
                self.logger.debug("Marked as seen: \(messageIdsToMark.count) messages")

                try await notificationsCleaner.cleanNotifications(
                    for: chatId,
                    messageIds: Array(messageIdsToMark)
                )
                self.logger.debug("Removed push notifications")
            } catch {
                self.logger.error("Can't mark due to error: \(error)")
            }
        }
    }

    func toggleReaction(messageId: String, emoji: String) {
        reactionToggles.submit(ReactionToggle(messageId: messageId, emoji: emoji))
    }

    func deleteMessage(messageId: String) {
        Task { [engine] in await engine.deleteProductKeptMessage(messageId: messageId) }
    }

    private func performReactionToggle(messageId: String, emoji: String) async {
        guard await !engine.toggleProductKeptReaction(messageId: messageId, emoji: emoji) else {
            return
        }

        do {
            let userOrigin = Chat.LocalMessage.Origin.user

            let ownReactions = try await engine.storedMessage(withId: messageId)?.reactions
                .filter { userOrigin == $0.origin } ?? []

            let hasReaction = ownReactions.contains { $0.emoji == emoji }

            if hasReaction {
                try await removeOwnReactions(ownReactions)
            } else {
                try await updateReactions(
                    from: ownReactions,
                    to: .init(
                        messageId: messageId,
                        emoji: emoji,
                        origin: userOrigin,
                        chatId: chatId,
                        timestamp: Date().toChatTimestamp()
                    )
                )
            }
        } catch {
            logger.error("\(error)")
        }
    }

    // The aggregate is derived from the stored rows by the message mapper, so sending is all that's needed.
    private func updateReactions(
        from ownReactions: [Chat.MessageReaction],
        to reaction: Chat.MessageReaction
    ) async throws {
        try await engine.sendUserMessage(with: .reacted(.init(
            messageId: reaction.messageId,
            emoji: reaction.emoji
        )))

        for reaction in ownReactions {
            try await engine.sendUserMessage(
                with: .reactionRemoved(.init(
                    messageId: reaction.messageId,
                    emoji: reaction.emoji
                ))
            )
        }
    }

    private func removeOwnReactions(
        _ ownReactions: [Chat.MessageReaction]
    ) async throws {
        for reaction in ownReactions {
            try await engine.sendUserMessage(
                with: .reactionRemoved(.init(
                    messageId: reaction.messageId,
                    emoji: reaction.emoji
                ))
            )
        }
    }

    func sendEdit(messageId: String, newText: String) {
        Task {
            do {
                let editedContent = Chat.RemoteMessageContentV1.MessageContent.EditedContent(
                    messageId: messageId,
                    newContent: .init(text: newText, attachments: nil)
                )

                // Send to peer
                try await engine.sendUserMessage(with: .edited(editedContent))
            } catch let error as ProductRoomStoreError where error.keptNothingOfUserWrite {
                await presenter?.didFailEditBeforeStored(messageId: messageId, text: newText)
            } catch {
                logger.error("\(error)")
            }
        }
    }

    func leaveChat() {
        Task {
            do {
                try await engine.leaveChat()
                await presenter?.didLeftChat()
            } catch {
                logger.error("Unexpected error: \(error)")
            }
        }
    }

    func blockUser() {
        Task {
            do {
                try await engine.blockUser()
                await presenter?.didBlockUser()
            } catch {
                logger.error("Unexpected error while blocking user: \(error)")
            }
        }
    }

    func unblockUser() {
        Task {
            do {
                try await engine.unblockUser()
            } catch {
                logger.error("Unexpected error while unblocking user: \(error)")
            }
        }
    }

    func acceptChatRequest() {
        Task {
            do {
                try await engine.acceptChatRequest()
            } catch {
                logger.error("Unexpect error while accepting request: \(error)")
            }
        }
    }

    func declineChatRequest() {
        Task {
            do {
                try await engine.declineChatRequest()
                await presenter?.didDeclineChatRequest()
            } catch {
                logger.error("Unexpect error while declining request: \(error)")
            }
        }
    }

    func cancelChatRequest() {
        Task { [engine, logger] in
            do {
                try await engine.cancelChatRequest()
            } catch ChatRequestCancelError.notPending {
                logger.debug("Chat request is no longer pending")
            } catch {
                logger.error("Unexpected error while cancelling request: \(error)")
            }
        }
    }

    func processAction(_ action: Chat.Action) {
        Task {
            await engine.processAction(action)
        }
    }

    func reclaimTransfer(messageId: Chat.MessageId, coinKeys: [Data]) {
        Task {
            do {
                try await reclaimCoinsService.reclaim(
                    coinKeys: coinKeys,
                    groupId: ChatTransferGroups.reclaim(messageId)
                )
            } catch {
                logger.error("Failed to reclaim transfer \(messageId): \(error)")
                await presenter?.didFailReclaim(messageId: messageId, error: error)
            }
        }
    }
}

extension ChatInteractor {
    func updateForegroundVisibility(isVisible: Bool) {
        guard let foregroundVisibilityReporter else {
            return
        }

        guard isVisible else {
            foregroundVisibilityReporter.updateVisibleScreen(.other)
            return
        }

        switch chatId {
        case let .person(accountId):
            foregroundVisibilityReporter.updateVisibleScreen(.chat(accountId: accountId))
        case let .chatExtension(chatExtensionId, _):
            foregroundVisibilityReporter.updateVisibleScreen(.chatExtension(extensionId: chatExtensionId))
        }
    }
}

private struct ChatFeedPolicy {
    var isFrozen = false
    var isIncomingRequest = false

    // An incoming request always holds its request message, so an empty feed means deletion.
    func allows(_ model: MessageListModel, hadMessages: Bool) -> Bool {
        guard !isFrozen else { return false }

        return !(isIncomingRequest && hadMessages && model.allMessages.isEmpty)
    }
}
