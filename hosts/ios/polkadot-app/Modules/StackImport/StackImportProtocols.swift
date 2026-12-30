import TrUAPIHost

protocol StackImportInteractorInputProtocol: AnyObject {
    /// Ends in one call to the output, unless ``cancel()``, ``decline()`` or another import comes first.
    func importStack(link: String)
    /// Stops the import, or drops the stack it offered.
    func cancel()
    /// ``cancel()``, because the person said no. If they picked that stack before and it did not open, the pick goes
    /// too.
    func decline()
    /// Picks the stack the output last offered for the next launch, and cancels the reminders of the one it replaces.
    /// `false` when that offer is gone. Throws, and changes nothing, when the stack's files cannot be kept.
    func confirm() throws -> Bool
}

@MainActor
protocol StackImportInteractorOutputProtocol: AnyObject {
    /// `isNewAddress` when the link gives the stack the app runs another address.
    func didOffer(_ stack: StackImport, isNewAddress: Bool)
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
