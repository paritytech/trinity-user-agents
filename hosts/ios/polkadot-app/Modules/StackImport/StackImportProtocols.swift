import TrUAPIHost

protocol StackImportInteractorInputProtocol: AnyObject {
    /// Ends in one call to the output, unless ``cancel()`` or another import comes first.
    func importStack(link: String)
    /// Stops the import, or declines the stack it offered. If the person picked that stack before and it did not open,
    /// the pick goes too.
    func cancel()
    /// Picks the stack the output last offered for the next launch. `false` when that offer is gone. Throws, and picks
    /// nothing, when the stack's files cannot be kept.
    func confirm() throws -> Bool
}

@MainActor
protocol StackImportInteractorOutputProtocol: AnyObject {
    func didOffer(_ stack: StackImport)
    func didFindRunningStack()
    func didFail(with error: Error)
}

@MainActor
protocol StackImportWireframeProtocol: AnyObject {
    // Each replaces the alert shown before.
    func showProgress(onCancel: @escaping () -> Void)
    func showQuestion(
        title: String,
        message: String,
        confirmTitle: String,
        onConfirm: @escaping () -> Void,
        onCancel: @escaping () -> Void
    )
    func showMessage(title: String, message: String?)

    /// iOS cannot start the app again, so tell the person to before calling this.
    func closeApp()
}

protocol StackImporting {
    func importStack(_ stack: BundledStack, databaseDirectory: String) async throws -> StackImport
}
