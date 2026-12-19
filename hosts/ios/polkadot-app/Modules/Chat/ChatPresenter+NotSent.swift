import Foundation

/// The input was cleared before the store refused the write, so what the user entered since is newer and stays.
/// A plain message comes back before text typed since. A reply or an edit comes back only to a clear input and
/// only with its context, so its text cannot go out as another message.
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
        guard view?.isInputClear == true else { return }
        handleReplyAction(for: replyToMessageId)
        // The banner comes back only while the screen still holds the quoted message.
        if view?.isInputClear == false {
            view?.restoreUnsentText(text)
        }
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
