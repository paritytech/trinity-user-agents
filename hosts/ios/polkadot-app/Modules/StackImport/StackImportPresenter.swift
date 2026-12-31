import Foundation
import TrUAPIHost

/// Takes a `stack` link, scanned or opened, and asks the person before the app switches to the stack it names.
@MainActor
final class StackImportPresenter {
    private let interactor: StackImportInteractorInputProtocol
    private let wireframe: StackImportWireframeProtocol

    init(interactor: StackImportInteractorInputProtocol, wireframe: StackImportWireframeProtocol) {
        self.interactor = interactor
        self.wireframe = wireframe
    }

    /// Asks before the import, because a product or a web page can open a link without a tap, and an import connects to
    /// the servers the link names.
    func open(link: URL) {
        interactor.cancel()
        wireframe.showQuestion(
            title: String(localized: .Stack.importLinkTitle),
            message: String(localized: .Stack.importLinkMessage),
            confirmTitle: String(localized: .Common.continue),
            onConfirm: { [weak self] in self?.importStack(at: link) },
            onCancel: {}
        )
    }
}

extension StackImportPresenter: StackImportInteractorOutputProtocol {
    func didOffer(_ stack: StackImport, isNewAddress: Bool) {
        let title: LocalizedStringResource
        let message: String
        switch stack {
        case let .imported(prompt):
            let name = prompt.displayName
            title = isNewAddress ? .Stack.importMovedTitle(name: name) : .Stack.importPromptTitle(name: name)
            message = prompt.message(isNewAddress ? .Stack.importMovedMessage : .Stack.importPromptMessage)
        case .bundled:
            title = .Stack.importBundledTitle
            message = String(localized: .Stack.importBundledMessage)
        }

        wireframe.showQuestion(
            title: String(localized: title),
            message: message,
            confirmTitle: String(localized: .Stack.importConfirm),
            onConfirm: { [weak self, interactor, wireframe] in
                do {
                    if try interactor.confirm() { wireframe.closeApp() }
                } catch {
                    self?.didFail(with: error)
                }
            },
            onCancel: { [interactor] in interactor.decline() }
        )
    }

    func didFindRunningStack() {
        wireframe.showMessage(title: String(localized: .Stack.importAlreadyRunning), message: nil)
    }

    func didFail(with error: Error) {
        wireframe.showMessage(
            title: String(localized: .Stack.importFailedTitle),
            message: message(for: error)
        )
    }
}

private extension StackImportPresenter {
    func importStack(at link: URL) {
        wireframe.showProgress { [interactor] in interactor.decline() }
        interactor.importStack(link: link.absoluteString)
    }

    func message(for error: Error) -> String {
        switch error {
        // `BundledStack.storageName()` reads the link before the import does.
        case NativeRuntimeConfigError.Invalid:
            String(localized: .Stack.importFailedLink)
        case StackImportError.ImportsNotAccepted:
            String(localized: .Stack.importFailedNotAccepted)
        case StackImportError.Expired(renewal: .unreachable):
            String(localized: .Stack.importFailedExpiredUnreachable)
        // Trying again works only once the publisher releases a newer descriptor.
        case StackImportError.Expired:
            String(localized: .Stack.importFailedExpired)
        // These two say what is wrong with the stack or its server, which a tester can pass on to its publisher.
        case let StackImportError.Unreachable(reason),
             let StackImportError.Refused(reason):
            reason
        default:
            String(localized: .Stack.importFailedOther)
        }
    }
}

extension StackImportPrompt {
    var displayName: String {
        name.isEmpty ? String(localized: .Stack.importPromptUnnamed) : name
    }
}

private extension StackImportPrompt {
    /// `explanation`, and each risk the core reports.
    func message(_ explanation: LocalizedStringResource) -> String {
        var parts = [explanation]
        if unsigned { parts.append(.Stack.importPromptUnsigned) }
        if localUnencrypted { parts.append(.Stack.importPromptUnencrypted) }
        if sharesBundledTld { parts.append(.Stack.importPromptSharedAccounts) }
        return parts.map { String(localized: $0) }.joined(separator: "\n\n")
    }
}
