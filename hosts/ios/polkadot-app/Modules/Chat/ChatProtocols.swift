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
    func leaveChat()
    func blockUser()
    func unblockUser()
    func acceptChatRequest()
    func declineChatRequest()
    func cancelChatRequest()
    func processAction(_ action: Chat.Action)
    func isMicrophoneDenied() -> Bool
    func reclaimTransfer(messageId: Chat.MessageId, coinKeys: [Data])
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

    /// The product deleted the message a reply quoted, so the reply was not sent.
    func didFailSendForUnavailableQuote(text: String)

    /// The store refused the message before it kept anything.
    func didFailSendBeforeStored(text: String, replyToMessageId: String?)

    /// The store refused the edit before it changed anything.
    func didFailEditBeforeStored(messageId: String, text: String)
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
