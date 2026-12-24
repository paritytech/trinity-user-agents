import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk

final class PeerChatPushRouteHandler: ChatPushRouteHandler {
    private let contactsStorage: ContactsLocalStorageServicing

    init(
        contactsStorage: ContactsLocalStorageServicing = ContactsLocalStorageService(),
        moduleNavigator: ModuleNavigating,
        logger: LoggerProtocol = Logger.shared,
        visibilityReporter: PushForegroundVisibilityReporting?
    ) {
        self.contactsStorage = contactsStorage

        super.init(
            moduleNavigator: moduleNavigator,
            logger: logger,
            visibilityReporter: visibilityReporter
        )
    }

    override func handle(_ route: PushNavigationRoute) -> Bool {
        guard case let .contactChat(userInfo) = route else {
            return false
        }

        resolveContact(userInfo)

        return true
    }
}

private extension PeerChatPushRouteHandler {
    func resolveContact(_ userInfo: [AnyHashable: Any]) {
        if let accountId = userInfo[PushNotificationKeys.accountId] as? AccountId {
            openChat(missingContactMessage: "No contact found for tapped chat notification") { [weak self] in
                try await self?.contactsStorage.getContact(by: accountId).asyncExecute()
            }
        } else if let pushId = userInfo[PushNotificationKeys.pushId] as? String {
            openChat(missingContactMessage: "No contact found for push id \(pushId)") { [weak self] in
                try await self?.contactsStorage.getContact(byPushId: pushId).asyncExecute()
            }
        }
    }

    func openChat(
        missingContactMessage: String,
        fetchContact: @escaping () async throws -> Chat.Contact?
    ) {
        Task { [weak self] in
            do {
                guard let contact = try await fetchContact() else {
                    self?.logger.warning(missingContactMessage)
                    return
                }

                await self?.handle(chatId: .person(contact.accountId))
            } catch {
                self?.logger.error("Contact lookup for tapped chat notification failed: \(error)")
            }
        }
    }

    @MainActor
    func handle(chatId: Chat.Id) {
        guard visibilityReporter?.isChatVisible(for: chatId) != true else {
            return
        }

        moduleNavigator.openChat(chatId)
    }
}
