import Foundation
import UserNotifications
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk

protocol PushNotificationsCleaning: AnyObject {
    func cleanNotifications(
        for chatId: Chat.Id,
        messageIds: [Chat.MessageId]
    ) async throws

    func cleanNotifications(from accountIds: Set<AccountId>) async
}

final class PushNotificationsCleaner {
    private let notificationService: UserNotificationServicing
    private let contactRepository: AnyDataProviderRepository<Chat.Contact>
    private let messageDecoder: ChatPushMessageDecoding

    init(
        notificationService: UserNotificationServicing,
        contactRepository: AnyDataProviderRepository<Chat.Contact>,
        messageDecoder: ChatPushMessageDecoding
    ) {
        self.notificationService = notificationService
        self.contactRepository = contactRepository
        self.messageDecoder = messageDecoder
    }
}

extension PushNotificationsCleaner: PushNotificationsCleaning {
    func cleanNotifications(
        for chatId: Chat.Id,
        messageIds: [Chat.MessageId]
    ) async throws {
        guard
            !messageIds.isEmpty,
            let accountId = chatId.accountId
        else {
            return
        }

        let contact = try await contactRepository
            .fetchOperation(by: { accountId.toHex() }, options: .init())
            .asyncExecute()

        guard let contact else {
            return
        }

        let notifications = await notificationService.deliveredNotifications()

        let uniqueMessageIds = Set(messageIds)

        let notificationIdentifiers: [String] = notifications.compactMap { notification in
            let userInfo = notification.request.content.userInfo

            guard
                let message = userInfo[PushNotificationKeys.message] as? String,
                let decodedMessage = try? messageDecoder.decodeMessage(message, for: contact)
            else {
                return nil
            }

            return uniqueMessageIds.contains(decodedMessage.messageId) ? notification.request.identifier : nil
        }

        guard !notificationIdentifiers.isEmpty else {
            return
        }
        notificationService.removeDeliveredNotifications(withIdentifiers: notificationIdentifiers)
    }

    func cleanNotifications(from accountIds: Set<AccountId>) async {
        let requests = await notificationService.deliveredNotifications().map(\.request)
        let identifiers = requests.identifiers(from: accountIds)

        guard !identifiers.isEmpty else {
            return
        }
        notificationService.removeDeliveredNotifications(withIdentifiers: identifiers)
    }
}

extension [UNNotificationRequest] {
    func identifiers(from accountIds: Set<AccountId>) -> [String] {
        filter { request in
            guard let accountId = request.content.userInfo[PushNotificationKeys.accountId] as? AccountId else {
                return false
            }
            return accountIds.contains(accountId)
        }
        .map(\.identifier)
    }
}

extension PushNotificationsCleaner {
    convenience init(
        storageFacade: StorageFacadeProtocol,
        notificationService: UserNotificationServicing = UserNotificationService.shared
    ) {
        self.init(
            notificationService: notificationService,
            contactRepository: AnyDataProviderRepository(
                storageFacade.createRepository(
                    filter: nil,
                    sortDescriptors: [],
                    mapper: AnyCoreDataMapper(ChatContactMapper())
                )
            ),
            messageDecoder: ChatPushMessageCoder(encryptionManager: ChatEncryptionManager())
        )
    }
}
