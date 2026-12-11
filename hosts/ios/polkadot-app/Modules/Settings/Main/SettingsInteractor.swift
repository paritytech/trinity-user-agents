import UIKit
import Foundation_iOS
import EventCenter
import Coinage

final class SettingsInteractor {
    weak var presenter: SettingsInteractorOutputProtocol?

    let logger: LoggerProtocol
    let mnemonicBackupHelper: MnemonicBackupHelperProtocol
    private let coinageService: CoinageServicing
    private let coinageBackupSyncService: CoinageBackupSyncServicing
    let selectedCurrencyManager: SelectedCurrencyManaging
    private let notificationCenter: NotificationCenter
    private let eventCenter: EventCenterProtocol
    private let chatContactDataProviderFactory: ChatContactDataProviderMaking
    private let recyclingStrategyProvider: any CoinageRecyclingStrategyProviding
    private let tabBarLabelsStore: any TabBarLabelsProviding
    private let tabBarAlwaysShownStore: any TabBarAlwaysShownProviding
    private var availabilityObserver: NSObjectProtocol?
    private var blockedContactsTask: Task<Void, Never>?
    private var privacyStrategyTask: Task<Void, Never>?
    private var tabBarLabelsTask: Task<Void, Never>?
    private var tabBarAlwaysShownTask: Task<Void, Never>?
    private var paymentsBackupTask: Task<Void, Never>?
    private var restoredBalanceTask: Task<Void, Never>?

    init(
        logger: LoggerProtocol,
        mnemonicBackupHelper: MnemonicBackupHelperProtocol,
        coinageService: CoinageServicing,
        coinageBackupSyncService: CoinageBackupSyncServicing,
        selectedCurrencyManager: SelectedCurrencyManaging = SelectedCurrencyManager.shared,
        notificationCenter: NotificationCenter = .default,
        eventCenter: EventCenterProtocol = EventCenter.shared,
        chatContactDataProviderFactory: ChatContactDataProviderMaking = ChatContactDataProviderFactory(),
        recyclingStrategyProvider: any CoinageRecyclingStrategyProviding = CoinageRecyclingStrategyStore.shared,
        tabBarLabelsStore: any TabBarLabelsProviding = TabBarLabelsStore.shared,
        tabBarAlwaysShownStore: any TabBarAlwaysShownProviding = TabBarAlwaysShownStore.shared
    ) {
        self.logger = logger
        self.mnemonicBackupHelper = mnemonicBackupHelper
        self.coinageService = coinageService
        self.coinageBackupSyncService = coinageBackupSyncService
        self.selectedCurrencyManager = selectedCurrencyManager
        self.notificationCenter = notificationCenter
        self.eventCenter = eventCenter
        self.chatContactDataProviderFactory = chatContactDataProviderFactory
        self.recyclingStrategyProvider = recyclingStrategyProvider
        self.tabBarLabelsStore = tabBarLabelsStore
        self.tabBarAlwaysShownStore = tabBarAlwaysShownStore
    }

    deinit {
        if let availabilityObserver {
            notificationCenter.removeObserver(availabilityObserver)
        }
        blockedContactsTask?.cancel()
        privacyStrategyTask?.cancel()
        tabBarLabelsTask?.cancel()
        tabBarAlwaysShownTask?.cancel()
        paymentsBackupTask?.cancel()
        restoredBalanceTask?.cancel()
    }
}

private extension SettingsInteractor {
    func configureAppVersion() {
        let bundle = Bundle.main
        let appVersion = bundle.appVersion ?? ""
        let buildVersion = bundle.appBuild ?? ""

        Task {
            await presenter?.didReceiveAppVersion((version: appVersion, build: buildVersion))
        }
    }

    func provideBackupAttention() {
        let needsAttention: Bool

        if !mnemonicBackupHelper.isAvailable {
            needsAttention = true
        } else {
            do {
                let hasBackup = try mnemonicBackupHelper.checkForBackup()
                needsAttention = !hasBackup
            } catch {
                logger.debug("Failed to check backup status: \(error)")
                needsAttention = true
            }
        }

        Task {
            await presenter?.didReceiveBackupAttention(isRequired: needsAttention)
        }
    }

    func subscribeToAvailabilityChanges() {
        guard availabilityObserver == nil else {
            return
        }

        availabilityObserver = notificationCenter.addObserver(
            forName: mnemonicBackupHelper.didChangeAvailabilityNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.provideBackupAttention()
        }
    }

    func subscribeToBackupStatusChanges() {
        eventCenter.add(observer: self, dispatchIn: .main)
    }

    func provideSelectedCurrency() {
        Task {
            await presenter?.didReceiveSelectedCurrency(selectedCurrencyManager.selectedCurrency.code)
        }
    }

    func subscribeToBlockedContacts() {
        blockedContactsTask = Task { [weak self, chatContactDataProviderFactory, logger] in
            let stream = chatContactDataProviderFactory.subscribeBlockedContacts()

            do {
                for try await contacts in stream {
                    await self?.presenter?.didReceiveHasBlockedUsers(!contacts.isEmpty)
                }
            } catch {
                logger.error("Blocked contacts subscription error: \(error)")
            }
        }
    }

    func subscribeToPrivacyStrategy() {
        privacyStrategyTask = Task { [weak self, recyclingStrategyProvider, logger] in
            do {
                for try await strategy in recyclingStrategyProvider.strategyStream() {
                    await self?.presenter?.didReceivePrivacyStrategy(strategy)
                }
            } catch {
                logger.error("Privacy strategy subscription error: \(error)")
            }
        }
    }

    func subscribeToPaymentsBackupStatus() {
        paymentsBackupTask = Task { [weak self, coinageService, logger] in
            do {
                for try await status in coinageService.subscribeAccountBackupStatus() {
                    await self?.presenter?.didReceivePaymentsBackupStatus(status)
                }
            } catch {
                logger.error("Payments backup status subscription error: \(error)")
            }
        }
    }

    func subscribeToRestoredBalance() {
        restoredBalanceTask = Task { [weak self, coinageBackupSyncService, logger] in
            do {
                for try await isWaiting in coinageBackupSyncService.showsRecoveredBalanceStream {
                    await self?.presenter?.didReceiveRestoredBalanceWaiting(isWaiting)
                }
            } catch {
                logger.error("Restored balance subscription error: \(error)")
            }
        }
    }

    func subscribeToTabBarLabels() {
        tabBarLabelsTask = Task { [weak self, tabBarLabelsStore, logger] in
            do {
                for try await isEnabled in tabBarLabelsStore.stream() {
                    await self?.presenter?.didReceiveTabBarLabelsEnabled(isEnabled)
                }
            } catch {
                logger.error("Tab bar labels subscription error: \(error)")
            }
        }
    }

    func subscribeToTabBarAlwaysShown() {
        tabBarAlwaysShownTask = Task { [weak self, tabBarAlwaysShownStore, logger] in
            do {
                for try await isOn in tabBarAlwaysShownStore.stream() {
                    await self?.presenter?.didReceiveTabBarAlwaysShown(isOn)
                }
            } catch {
                logger.error("Tab bar always shown subscription error: \(error)")
            }
        }
    }
}

// MARK: - SettingsInteractorInputProtocol

extension SettingsInteractor: SettingsInteractorInputProtocol {
    func setup() {
        subscribeToPrivacyStrategy()
        subscribeToTabBarLabels()
        subscribeToTabBarAlwaysShown()
        subscribeToPaymentsBackupStatus()
        subscribeToRestoredBalance()
        configureAppVersion()
        subscribeToAvailabilityChanges()
        subscribeToBackupStatusChanges()
        provideBackupAttention()
        provideSelectedCurrency()
        subscribeToBlockedContacts()
    }

    func savePrivacyStrategy(_ strategy: RecyclingStrategyType) {
        recyclingStrategyProvider.save(strategy: strategy)
    }

    func saveTabBarLabelsEnabled(_ isEnabled: Bool) {
        tabBarLabelsStore.save(isEnabled: isEnabled)
    }

    func saveTabBarAlwaysShown(_ isOn: Bool) {
        tabBarAlwaysShownStore.save(isEnabled: isOn)
    }
}

extension SettingsInteractor: AppEventVisiting {
    func processBackupStatusChanged(event _: BackupStatusChanged) {
        provideBackupAttention()
    }

    func processSelectedCurrencyChanged(event _: SelectedCurrencyChanged) {
        provideSelectedCurrency()
    }
}
