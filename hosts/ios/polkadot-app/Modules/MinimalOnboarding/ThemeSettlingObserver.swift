/// Root learns the theme step is done only once an account is restored, so going back from recovery, or leaving the
/// app there, still starts on the Minimal screen.
@MainActor
final class ThemeSettlingObserver: RootStateObserving {
    private let root: RootStateObserving
    private let storage: ThemeSelectionStoring

    init(root: RootStateObserving, storage: ThemeSelectionStoring) {
        self.root = root
        self.storage = storage
    }

    func didRestoreWallets() {
        storage.setSelected()
        root.didRestoreWallets()
    }

    func didDecideBroken() {
        storage.setSelected()
        root.didDecideBroken()
    }

    func didCreateWallets() { root.didCreateWallets() }
    func didClaimUsername() { root.didClaimUsername() }
    func didDecideClaim() { root.didDecideClaim() }
    func didSelectTheme() { root.didSelectTheme() }
    func didSettleInstallationStatus() { root.didSettleInstallationStatus() }
    func didConfirmDeviceTransfer(_ request: DeviceTransferRequest) { root.didConfirmDeviceTransfer(request) }
}
