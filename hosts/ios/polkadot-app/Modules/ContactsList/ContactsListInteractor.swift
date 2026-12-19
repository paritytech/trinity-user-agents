import Foundation
import AsyncExtensions
import ChainRegistry
import UIKit

final class ContactsListInteractor {
    weak var presenter: ContactsListInteractorOutputProtocol?

    let chatContactDataProviderFactory: ChatContactDataProviderMaking
    let chatExtensionsRegistry: ChatExtensionsRegistering
    let logger: LoggerProtocol

    private weak var foregroundVisibilityReporter: PushForegroundVisibilityReporting?
    private var task: Task<Void, Never>?
    private let observation = ChatScreenObservation()

    init(
        chatContactDataProviderFactory: ChatContactDataProviderMaking,
        chatExtensionsRegistry: ChatExtensionsRegistering,
        foregroundVisibilityReporter: PushForegroundVisibilityReporting?,
        logger: LoggerProtocol
    ) {
        self.chatContactDataProviderFactory = chatContactDataProviderFactory
        self.chatExtensionsRegistry = chatExtensionsRegistry
        self.foregroundVisibilityReporter = foregroundVisibilityReporter
        self.logger = logger
    }

    deinit {
        task?.cancel()
    }
}

extension ContactsListInteractor: ContactsListInteractorInputProtocol {
    @MainActor func setup() {
        observation.bind(foreground: UIApplication.shared.applicationState != .background) { [weak self] active in
            self?.task?.cancel()
            self?.task = nil
            if active { self?.subscribeForChanges() }
        }
    }

    func notifyViewAppeared() {
        observation.setVisible(true)
        foregroundVisibilityReporter?.updateVisibleScreen(.chatList)
    }

    func notifyViewDisappeared() {
        observation.setVisible(false)
        foregroundVisibilityReporter?.updateVisibleScreen(.other)
    }

    func entryRoute(for model: ChatOpenModel) async throws -> ChatExtensionEntryRoute {
        try await chatExtensionsRegistry.entryRoute(for: model)
    }
}

private enum ListChangeEvent {
    case chatsUpdated([Chat.LocalModel])
    case extensionsChanged
}

private extension ContactsListInteractor {
    func subscribeForChanges() {
        task = Task { [weak self, chatContactDataProviderFactory, chatExtensionsRegistry, logger] in
            guard !Task.isCancelled else { return }
            let chatsStream = chatContactDataProviderFactory.subscribeChatsWithPredicate(
                .chatWithNonBlockedContact(),
                mergesRustRooms: true
            )
            let extensionChanges = chatExtensionsRegistry.onChangeStream

            var latestChats: [Chat.LocalModel]?

            // peer metadata now depends on bot changes thus we need to update the list
            let chatsEvents = chatsStream.map { ListChangeEvent.chatsUpdated($0) }.eraseToAnyAsyncSequence()
            let extensionEvents = extensionChanges.map { _ in ListChangeEvent.extensionsChanged }
                .eraseToAnyAsyncSequence()

            do {
                for try await event in merge(chatsEvents, extensionEvents) {
                    // The merge iterator cancels both upstream tasks on its next call.
                    guard !Task.isCancelled else { continue }
                    if case let .chatsUpdated(chats) = event {
                        latestChats = chats
                    }

                    if let latestChats { await self?.handleChats(latestChats) }
                }

                logger.debug("Streams ended")
            } catch {
                guard !Task.isCancelled else { return }
                logger.error("Unexpected error: \(error)")
                await self?.presenter?.didReceive(error: error)
            }
        }
    }

    func handleChats(_ chats: [Chat.LocalModel]) async {
        var newIncomingRequestCount = 0
        var pendingIncomingRequestCount = 0

        var nonIncomingRequestChats: [ChatWithPeerMetadata] = []

        chats.forEach { chat in
            switch chat.peer {
            case let .person(contact) where contact.hasIncomingChatRequest:
                pendingIncomingRequestCount += 1

                if
                    contact.hasNewIncomingChatRequest {
                    newIncomingRequestCount += 1
                }

            case .person:
                nonIncomingRequestChats.append(chat.chatWithPeerMetadata(using: chatExtensionsRegistry))

            case let .chatExtension(extId, _):
                if chatExtensionsRegistry.hasChatExtension(for: extId) {
                    nonIncomingRequestChats.append(chat.chatWithPeerMetadata(using: chatExtensionsRegistry))
                }
            }
        }

        let model = ChatListModel(
            establishedChats: nonIncomingRequestChats,
            pendingIncomingRequestCount: pendingIncomingRequestCount,
            newIncomingRequestCount: newIncomingRequestCount
        )

        await MainActor.run {
            guard !Task.isCancelled else { return }
            presenter?.didReceive(model: model)
        }
    }
}
