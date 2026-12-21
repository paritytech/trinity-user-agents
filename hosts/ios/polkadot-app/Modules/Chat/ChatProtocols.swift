import Foundation
import PolkadotUI
import SubstrateSdk
import PhotosUI
import UIKit
import UIKitExt

protocol ChatViewProtocol: ControllerBackedProtocol {
    func didReceive(viewModel: ChatViewLayout.ViewModel)
    func didReceive(footer: (any HashableContentConfiguration)?)
    func didReceive(callActions: [ChatCallType])
    func didReceive(contactMenu: UIMenu?)
    func showReply(messageId: String, username: String, text: String)
    func showEdit(messageId: String, currentText: String)
    func showReactionDetails(viewModel: ReactionDetailsViewModel)
    /// Scrolls to the message now, or when it arrives in the window.
    func scrollToMessage(_ messageId: String)
    /// Stops waiting for a message the room does not hold.
    func cancelScroll(toMessage messageId: String)
    func restoreUnsentText(_ text: String)
    /// Whether the input holds no text, reply or edit, as a send leaves it.
    var isInputClear: Bool { get }
}

@MainActor
protocol ChatPresenterProtocol: AnyObject {
    var chatId: Chat.Id? { get }

    func setup()
    func send(text: String, replyToMessageId: String?)
    func sendEdit(messageId: String, newText: String)
    func viewWillAppear()
    func viewWillDisappear()
    func readVisibleMessages(_ identifiers: [String])

    func makeTransfer()
    func showAttachmentSelection()
    func startCall(_ callType: ChatCallType)
    func onReply(for messageId: String)
    func onScrollToBottom()
    func onScrollToReaction()
    /// The user scrolled near the oldest message of the window.
    func loadOlderMessages()
    /// The user scrolled near the newest message of the window.
    func loadNewerMessages()
    /// The user tapped a reply quote whose message is not in the window.
    func jumpToMessage(_ messageId: String)
}

protocol ChatInteractorInputProtocol: AnyObject {
    @MainActor func setup()

    func send(
        text: String?,
        attachments: [ProcessedAttachment]?,
        replyToMessageId: String?
    )

    func sendEdit(messageId: String, newText: String)
    func notifyViewAppeared()
    func notifyViewDisappeared()
    /// `visible` says whether the screen showed the messages. A product room reads only messages it showed; a person
    /// chat also reads messages the user scrolled past to the newest and messages the screen cannot draw.
    func readMessages(_ identifiers: [Chat.MessageId], visible: Bool)
    func toggleReaction(messageId: String, emoji: String)
    /// Deletes a message of the user in a room whose product keeps its messages.
    func deleteMessage(messageId: String)
    func leaveChat()
    func blockUser()
    func unblockUser()
    func acceptChatRequest()
    func declineChatRequest()
    func cancelChatRequest()
    func processAction(_ action: Chat.Action)
    func isMicrophoneDenied() -> Bool
    func reclaimTransfer(messageId: Chat.MessageId, coinKeys: [Data])
    /// Asks for the page before the window of a room that pages.
    func loadOlderMessages()
    /// Asks for the pages after the window of a room that pages.
    func loadNewerMessages()
    /// Asks for pages until the message is in the window.
    func jump(to messageId: Chat.MessageId)
    /// Sends a message of the user that failed again under its id.
    func retryFailedSend(messageId: Chat.MessageId)
    /// Sends the text of a message of the user that failed again as a new message.
    func sendFailedTextAgain(messageId: Chat.MessageId)
    /// Drops a message of the user that failed.
    func discardFailedSend(messageId: Chat.MessageId)
}

@MainActor
protocol ChatInteractorOutputProtocol: AnyObject {
    func didReceive(metadata: MessageListMetadata)

    func didReceive(listModel: MessageListModel)

    func didReceiveFooter(_ footer: (any HashableContentConfiguration)?)

    func didReceiveRefusal(_ notice: String)

    func didLeftChat()

    func didBlockUser()

    func didDeclineChatRequest()

    func didFailReclaim(messageId: Chat.MessageId, error: Error)

    func didRemoveChat()

    func didFailSendToLeftChat()

    /// A jump ended. `found` is false when the room does not hold the message.
    func didJump(to messageId: Chat.MessageId, found: Bool)
    /// The product deleted the message a reply quoted, so the reply was not sent.
    func didFailSendForUnavailableQuote(text: String)

    /// The message was not sent: nothing of it was kept, or the host cannot tell whether the product took it.
    func didFailSend(_ error: ProductRoomStoreError, text: String, replyToMessageId: String?)

    /// The edit was not saved: nothing of it was kept, or the host cannot tell whether the product took it.
    func didFailEdit(_ error: ProductRoomStoreError, messageId: String, text: String)
}

@MainActor
protocol ChatWireframeProtocol: AnyObject, AlertPresentable, ErrorPresentable {
    func showSendAsset(
        from view: ControllerBackedProtocol?,
        chatMetadata: ChatMetadata
    )

    func makeContactActionsMenu(
        from view: ControllerBackedProtocol?,
        chatMetadata: ChatMetadata,
        actions: [Chat.PeerAction],
        delegate: ChatMoreActionsDelegate
    ) -> UIMenu

    func showCall(
        from view: ControllerBackedProtocol?,
        chatMetadata: ChatMetadata,
        callType: ChatCallType
    )

    func presentMicrophoneAccessDenied(from view: ControllerBackedProtocol?)

    func showEditHistory(
        from view: ControllerBackedProtocol?,
        messageId: String,
        chatId: Chat.Id
    )

    func dismissChat(from view: ControllerBackedProtocol?)

    func dismissPresentedScreens(from view: ControllerBackedProtocol?)

    func showChatRequestConfirmation(
        from view: ControllerBackedProtocol?,
        viewModel: ChatRequestConfirmationViewModel,
        onConfirm: @escaping () -> Void
    )

    func showDocument(at url: URL)

    func showImagePicker(
        from view: ControllerBackedProtocol?,
        onAttachmentSelected: @escaping (([ChatAttachmentProviding]) -> Void)
    )

    func showAttachmentSelection(
        from view: ControllerBackedProtocol?,
        providers: [ChatAttachmentProviding],
        onComplete: @escaping (ProcessedAttachmentResult) -> Void
    )

    func showAttachmentPreview(
        from view: ControllerBackedProtocol?,
        attachment: Chat.LocalMessage.Content.Attachment
    )
}

protocol ImagePickerDelegate: AnyObject {
    func imagePicker(didSelectImageAt url: URL)
    func imagePickerDidCancel()
}

protocol ChatAttachmentPreviewDelegate: AnyObject {
    func attachmentPreview(didComplete text: String, attachment: ProcessedAttachment)
}

protocol ChatMoreActionsDelegate: AnyObject {
    func didConfirmLeaveChat()
    func didConfirmBlockUser()
}
