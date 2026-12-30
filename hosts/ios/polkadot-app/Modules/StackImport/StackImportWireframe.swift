import UIKit
import UIKitExt

@MainActor
final class StackImportWireframe: StackImportWireframeProtocol, AlertPresentable {
    private final class AlertAnchor: UIViewController, ControllerBackedProtocol {}

    private let application: UIApplication
    private let logger: LogFlushing
    private var window: PromptWindow?

    init(application: UIApplication, logger: LogFlushing) {
        self.application = application
        self.logger = logger
    }

    func showProgress(onCancel: @escaping () -> Void) {
        show(title: String(localized: .Stack.importProgress), message: nil, actions: [
            makeAction(String(localized: .Common.cancel), style: .cancel, handler: onCancel)
        ])
    }

    func showQuestion(
        title: String,
        message: String,
        confirmTitle: String,
        onConfirm: @escaping () -> Void,
        onCancel: @escaping () -> Void
    ) {
        show(title: title, message: message, actions: [
            makeAction(confirmTitle, style: .normal, handler: onConfirm),
            makeAction(String(localized: .Common.cancel), style: .cancel, handler: onCancel)
        ])
    }

    func showMessage(title: String, message: String?) {
        show(title: title, message: message, actions: [
            makeAction(String(localized: .Common.close), style: .cancel, handler: {})
        ])
    }

    func closeApp() {
        logger.flush()
        exit(0)
    }
}

private extension StackImportWireframe {
    /// Each alert gets a new window, because UIKit drops an alert presented while the one before is still closing.
    func show(title: String, message: String?, actions: [AlertPresentableAction]) {
        window?.hide()
        guard let windowScene = application.foregroundWindowScene else { return }

        let window = PromptWindow(windowScene: windowScene)
        self.window = window
        let anchor = AlertAnchor()
        window.show(anchor)
        present(
            viewModel: AlertPresentableViewModel(title: title, message: message, actions: actions),
            style: .alert,
            from: anchor
        )
    }

    func makeAction(
        _ title: String,
        style: AlertPresentableAction.Style,
        handler: @escaping () -> Void
    ) -> AlertPresentableAction {
        AlertPresentableAction(title: title, style: style) { [weak self] in
            self?.window?.hide()
            handler()
        }
    }
}
