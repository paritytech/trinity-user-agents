import Foundation

extension ChatPresenter {
    @MainActor
    func didFailSendToLeftChat() {
        wireframe.present(
            message: String(localized: .chatPeerLeft(username: metadata?.peerName ?? "")),
            title: nil,
            closeAction: String(localized: .Common.close),
            from: view
        )
    }

    @MainActor
    func closeScreensIfPeerLeaves(transitioningTo newMetadata: MessageListMetadata) {
        guard metadata?.isPeerLeft != true, newMetadata.isPeerLeft else {
            return
        }

        wireframe.dismissPresentedScreens(from: view)
    }
}
