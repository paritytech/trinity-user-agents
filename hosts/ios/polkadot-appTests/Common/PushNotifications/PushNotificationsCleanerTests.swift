import Foundation
import Testing
import UserNotifications
@testable import polkadot_app

struct PushNotificationsCleanerTests {
    private let removedAccountId = Data(repeating: 0x01, count: 32)
    private let otherAccountId = Data(repeating: 0x02, count: 32)

    @Test(arguments: RequestCase.allCases)
    func matchesOnlyRequestsOfRemovedPeer(_ requestCase: RequestCase) {
        let request = makeRequest(identifier: "request", userInfo: userInfo(for: requestCase))

        let identifiers = [request].identifiers(from: [removedAccountId])

        let expected = requestCase.expectsMatch ? ["request"] : []
        #expect(identifiers == expected)
    }
}

extension PushNotificationsCleanerTests {
    enum RequestCase: CaseIterable {
        case removedPeer
        case otherPeer
        case noAccountId
        case nonChatPayload

        var expectsMatch: Bool {
            self == .removedPeer
        }
    }
}

private extension PushNotificationsCleanerTests {
    func userInfo(for requestCase: RequestCase) -> [AnyHashable: Any] {
        switch requestCase {
        case .removedPeer:
            [PushNotificationKeys.accountId: removedAccountId]
        case .otherPeer:
            [PushNotificationKeys.accountId: otherAccountId]
        case .noAccountId:
            [:]
        case .nonChatPayload:
            [PushNotificationKeys.pushSource: 1]
        }
    }

    func makeRequest(identifier: String, userInfo: [AnyHashable: Any]) -> UNNotificationRequest {
        let content = UNMutableNotificationContent()
        content.userInfo = userInfo
        return UNNotificationRequest(identifier: identifier, content: content, trigger: nil)
    }
}
