import Foundation

/// The paging and jump parts of the room screen.
@MainActor
extension ChatPresenter {
    func loadOlderMessages() {
        interactor.loadOlderMessages()
    }

    func loadNewerMessages() {
        interactor.loadNewerMessages()
    }

    /// A quote the product gave nothing for names a message the product no longer has, so no page can hold it.
    func jumpToMessage(_ messageId: String) {
        guard listModel?.quote(of: messageId) != .unavailable else {
            didJump(to: messageId, found: false)
            return
        }

        interactor.jump(to: messageId)
    }

    /// A quote whose message the room no longer holds says so, and the chat stops waiting to scroll there.
    func didJump(to messageId: Chat.MessageId, found: Bool) {
        guard found else {
            view?.cancelScroll(toMessage: messageId)
            let notice = String(localized: .chatReplyUnavailableNotice)
            view?.controller.showToast(message: notice, type: .error, duration: 4)
            return
        }

        view?.scrollToMessage(messageId)
    }
}
