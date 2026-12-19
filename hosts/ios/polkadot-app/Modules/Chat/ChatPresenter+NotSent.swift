import Foundation

/// The input was cleared before the write failed, so what the user entered since is newer and stays.
/// A plain message comes back before text typed since, unless the input shows a reply or an edit. A reply or an
/// edit comes back only to a clear input and only with its context, so its text cannot go out as another message.
/// An outcome the host cannot tell may have reached the product, so its text stays out and nothing says it failed.
extension ChatPresenter {
    @MainActor
    func didFailSend(_ error: ProductRoomStoreError, text: String, replyToMessageId: String?) {
        if error != .outcomeUnknown {
            restoreUnsent(text: text, replyToMessageId: replyToMessageId)
        }
        tell(error)
    }

    @MainActor
    func didFailEdit(_ error: ProductRoomStoreError, messageId: String, text: String) {
        if error != .outcomeUnknown, view?.isInputClear == true {
            view?.showEdit(messageId: messageId, currentText: text)
        }
        tell(error)
    }

    @MainActor
    private func restoreUnsent(text: String, replyToMessageId: String?) {
        guard let replyToMessageId else {
            if !text.isEmpty {
                view?.restoreUnsentText(text)
            }
            return
        }
        guard view?.isInputClear == true, listModel?.getMessage(by: replyToMessageId) != nil, metadata != nil else {
            return
        }
        // The input takes the text back only while it shows no reply, so the text goes first.
        view?.restoreUnsentText(text)
        handleReplyAction(for: replyToMessageId)
    }

    /// A refusal of the product already showed its own notice.
    @MainActor
    private func tell(_ error: ProductRoomStoreError) {
        let message: String
        switch error {
        case .refused:
            return
        case .outcomeUnknown:
            message = String(localized: .chatMessageUnconfirmed)
        default:
            message = String(localized: .chatMessageNotSent)
        }
        wireframe.present(
            message: message,
            title: nil,
            closeAction: String(localized: .Common.close),
            from: view
        )
    }
}
