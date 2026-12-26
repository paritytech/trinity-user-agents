import UIKit

/// Says at every launch that the app runs an imported stack, or that it runs its own because the imported one did not
/// open. It has a window of its own, so the person sees it during onboarding too, before they claim a username.
@MainActor
final class ImportedStackNoticePresenter {
    private let stackPick: StackPick
    private let windowScene: UIWindowScene
    private var window: TopNoticeWindow?

    init(stackPick: StackPick, windowScene: UIWindowScene) {
        self.stackPick = stackPick
        self.windowScene = windowScene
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
        let notice = TopNoticeWindow(windowScene: windowScene)
        // The app's other notices come up at launch too, in the same place, and would cover this one.
        notice.windowLevel = .alert - 0.5
        window = notice
        notice.show(StackNoticeView(message: message) { [weak self] in
            self?.window?.hide()
        })
    }
}
