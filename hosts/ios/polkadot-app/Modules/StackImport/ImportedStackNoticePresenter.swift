import Foundation

/// Says at every launch that the app runs an imported stack, or that it runs its own because the imported one did not
/// open. Its wireframe has a window of its own, so the person sees it during onboarding too, before they claim a
/// username.
@MainActor
final class ImportedStackNoticePresenter {
    private let stackPick: StackPick
    private let wireframe: StackNoticeWireframeProtocol

    init(stackPick: StackPick, wireframe: StackNoticeWireframeProtocol) {
        self.stackPick = stackPick
        self.wireframe = wireframe
    }

    func setup() {
        switch stackPick {
        case .bundled:
            break
        case let .running(name):
            show(.Stack.noticeImported(name: name))
        case let .notOpened(name):
            show(.Stack.noticeImportedNotOpened(name: name))
        }
    }
}

private extension ImportedStackNoticePresenter {
    func show(_ message: LocalizedStringResource) {
        wireframe.show(message) { [weak wireframe] in wireframe?.hide() }
    }
}
