import Foundation

extension ChatPresenter {
    @MainActor
    func didFailSendForUnavailableQuote(text: String) {
        view?.restoreUnsentText(text)
        wireframe.present(
            message: String(localized: .chatQuotedMessageUnavailable),
            title: nil,
            closeAction: String(localized: .Common.close),
            from: view
        )
    }
}
