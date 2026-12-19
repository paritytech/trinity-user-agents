import Foundation

/// The input was cleared before the store refused the write, so what the user entered since is newer and stays.
/// A plain message comes back before text typed since, unless the input shows a reply or an edit. A reply or an
/// edit comes back only to a clear input and only with its context, so its text cannot go out as another message.
extension ChatPresenter {
    @MainActor
    func didFailSendBeforeStored(text: String, replyToMessageId: String?) {
        restoreUnsent(text: text, replyToMessageId: replyToMessageId)
        presentNotSent()
    }

    @MainActor
    func didFailEditBeforeStored(messageId: String, text: String) {
        if view?.isInputClear == true {
            view?.showEdit(messageId: messageId, currentText: text)
        }
        presentNotSent()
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

    @MainActor
    private func presentNotSent() {
        wireframe.present(
            message: String(localized: .chatMessageNotSent),
            title: nil,
            closeAction: String(localized: .Common.close),
            from: view
        )
    }
}
