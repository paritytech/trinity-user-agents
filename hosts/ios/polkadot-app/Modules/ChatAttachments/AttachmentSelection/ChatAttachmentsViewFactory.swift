import Foundation
import Operation_iOS
import Keystore_iOS

@MainActor
enum ChatAttachmentsViewFactory {
    static func createView(
        providers: [ChatAttachmentProviding],
        flowState: ChatFlowState,
        onComplete: @escaping (ProcessedAttachmentResult) -> Void
    ) -> ChatAttachmentsViewProtocol? {
        let interactor = ChatAttachmentsInteractor(
            providers: providers,
            uploadStore: AttachmentStore.uploads(),
            audioSessionManager: flowState.audioSessionManager
        )

        let wireframe = ChatAttachmentsWireframe()

        let presenter = ChatAttachmentsPresenter(
            interactor: interactor,
            wireframe: wireframe,
            onComplete: onComplete
        )

        let view = ChatAttachmentsViewController(presenter: presenter)

        presenter.view = view
        interactor.presenter = presenter

        return view
    }
}
