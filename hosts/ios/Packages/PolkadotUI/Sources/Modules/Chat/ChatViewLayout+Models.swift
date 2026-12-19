import Foundation

public extension ChatViewLayout {
    struct ViewModel {
        let headerConfiguration: ChatHeaderConfiguration
        let chatInputConfiguration: (any ChatInputViewConfigurationProtocol)?
        let initiallyVisibleMessageIdentifier: ItemIdentifierType?
        let firstUnreadMessageIdentifier: ItemIdentifierType?
        let isReady: Bool
        let scrollDownConfiguration: ScrollDownButtonConfiguration
        let scrollToReactionConfiguration: ScrollToReactionButtonConfiguration
        let sections: [Section]
        let footerConfiguration: (any HashableContentConfiguration)?
        let placeholder: String?
        /// The state of each end of the window. A room whose product keeps its messages pages; other rooms hold
        /// every message.
        public var paging: Paging = .complete

        public init(
            headerConfiguration: ChatHeaderConfiguration,
            chatInputConfiguration: (any ChatInputViewConfigurationProtocol)?,
            initiallyVisibleMessageIdentifier: ItemIdentifierType? = nil,
            firstUnreadMessageIdentifier: ItemIdentifierType? = nil,
            isReady: Bool = true,
            scrollDownConfiguration: ScrollDownButtonConfiguration,
            scrollToReactionConfiguration: ScrollToReactionButtonConfiguration = .init(),
            sections: [Section],
            footerConfiguration: (any HashableContentConfiguration)?,
            placeholder: String? = nil
        ) {
            self.headerConfiguration = headerConfiguration
            self.chatInputConfiguration = chatInputConfiguration
            self.scrollDownConfiguration = scrollDownConfiguration
            self.scrollToReactionConfiguration = scrollToReactionConfiguration
            self.sections = sections
            self.initiallyVisibleMessageIdentifier = initiallyVisibleMessageIdentifier
            self.firstUnreadMessageIdentifier = firstUnreadMessageIdentifier
            self.isReady = isReady
            self.footerConfiguration = footerConfiguration
            self.placeholder = placeholder
        }
    }
}

public extension ChatViewLayout.ViewModel {
    struct ScrollDownButtonConfiguration {
        let available: Bool
        let unreadCount: Int

        public init(
            available: Bool = true,
            unreadCount: Int = 0
        ) {
            self.available = available
            self.unreadCount = unreadCount
        }
    }
}

public extension ChatViewLayout.ViewModel {
    struct ScrollToReactionButtonConfiguration {
        let targetMessageId: String?

        public init(targetMessageId: String? = nil) {
            self.targetMessageId = targetMessageId
        }
    }
}

public extension ChatViewLayout {
    struct Section {
        let identifier: String
        let dateText: String
        public let messages: [IdentifiableAnyContentConfiguration<ChatViewLayout.ItemIdentifierType>]

        public init(
            identifier: String,
            dateText: String,
            messages: [IdentifiableAnyContentConfiguration<ChatViewLayout.ItemIdentifierType>]
        ) {
            self.identifier = identifier
            self.dateText = dateText
            self.messages = messages
        }
    }
}
