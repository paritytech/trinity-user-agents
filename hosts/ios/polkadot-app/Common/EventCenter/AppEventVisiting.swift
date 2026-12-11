import Foundation
import EventCenter

protocol AppEventVisiting: EventVisitorProtocol {
    func processSelectedUsernameChanged(event: SelectedUsernameChanged)
    func processBackupStatusChanged(event: BackupStatusChanged)
    func processSelectedCurrencyChanged(event: SelectedCurrencyChanged)
    func processStackChainConfigChanged(event: StackChainConfigChanged)
}

extension AppEventVisiting {
    func processSelectedUsernameChanged(event _: SelectedUsernameChanged) {}
    func processBackupStatusChanged(event _: BackupStatusChanged) {}
    func processSelectedCurrencyChanged(event _: SelectedCurrencyChanged) {}
    func processStackChainConfigChanged(event _: StackChainConfigChanged) {}
}
