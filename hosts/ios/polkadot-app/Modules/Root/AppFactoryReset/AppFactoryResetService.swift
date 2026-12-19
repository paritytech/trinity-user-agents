#if TESTNET_FEATURE
    import Foundation
    import Kingfisher
    import Security
    import UserNotifications
    import Keystore_iOS
    import Operation_iOS
    import AlarmKit
    import Products

    /// The scene restart that follows keeps the process, so in-memory state derived from the wiped data
    /// (the cached TLD, the applied remote config) is torn down here alongside the storage.
    final class AppFactoryResetService {
        private let tldProvider: DotNsTldProviding
        private let remoteConfig: AppliedConfigDiscarding
        private let initializer: AppSharedInitializing
        private let mnemonicBackupHelper: MnemonicBackupHelperProtocol
        private let notificationCenter: UNUserNotificationCenter
        private let logger: LoggerProtocol

        init(
            tldProvider: DotNsTldProviding,
            remoteConfig: AppliedConfigDiscarding,
            initializer: AppSharedInitializing,
            mnemonicBackupHelper: MnemonicBackupHelperProtocol,
            notificationCenter: UNUserNotificationCenter = .current(),
            logger: LoggerProtocol
        ) {
            self.tldProvider = tldProvider
            self.remoteConfig = remoteConfig
            self.initializer = initializer
            self.mnemonicBackupHelper = mnemonicBackupHelper
            self.notificationCenter = notificationCenter
            self.logger = logger
        }

        /// Answers whether the reset was performed. False means it aborted before destroying
        /// anything; the caller must not present the reset as complete.
        func resetAllData() async -> Bool {
            // The process survives reset. Drop the cached runtime before closing its chat handle.
            await DashboardServices.manager.reset()
            do {
                try await ProductChatStoreProvider.shared.closeForReset()
            } catch {
                logger.error("App reset aborted: Rust chat store did not close: \(error)")
                return false
            }

            // Keep the gate closed through retries and until the legacy source has gone too.
            do {
                try ChatDatabaseLocation.removeDatabaseDirectory()
            } catch {
                logger.error("App reset aborted: Rust chat database could not be removed: \(error)")
                return false
            }

            if #available(iOS 26.0, *) {
                clearAlarmKitAlarms()
            }
            deleteAllKeychainItems()
            eraseAllUserDefaults()
            tldProvider.reset()
            await remoteConfig.discardAppliedConfig()
            clearAllNotifications()
            deleteCloudBackup()
            deleteCoreDataDatabases()
            await clearSDKCaches()
            ProductChatStoreProvider.shared.reset()
            // Last: applying a config syncs the chain registry, which must not write into stores being deleted.
            await initializer.refetchConfig()

            logger.debug("App reset performed")
            return true
        }
    }

    private extension AppFactoryResetService {
        func deleteAllKeychainItems() {
            let classes: [CFString] = [
                kSecClassKey,
                kSecClassGenericPassword,
                kSecClassInternetPassword,
                kSecClassCertificate,
                kSecClassIdentity
            ]

            for secClass in classes {
                let query: [CFString: Any] = [kSecClass: secClass]
                let status = SecItemDelete(query as CFDictionary)
                if status != errSecSuccess, status != errSecItemNotFound {
                    logger.error("Keychain wipe failed for class \(secClass), status=\(status)")
                }
            }
        }

        @available(iOS 26.0, *)
        func clearAlarmKitAlarms() {
            do {
                for alarm in try AlarmManager.shared.alarms {
                    try AlarmManager.shared.cancel(id: alarm.id)
                }
            } catch {
                logger.error("Failure to cancel alarm: \(error)")
            }
        }

        func clearAllNotifications() {
            notificationCenter.removeAllPendingNotificationRequests()
            notificationCenter.removeAllDeliveredNotifications()
        }

        func deleteCloudBackup() {
            do {
                try mnemonicBackupHelper.deleteMnemonic()
            } catch {
                logger.error("Failed to delete cloud backup: \(error)")
            }
        }

        func eraseAllUserDefaults() {
            SettingsManager.shared.removeAll()

            for suiteName in [SharedContainerGroup.name, ContentHashCache.suiteName] {
                let defaults = UserDefaults(suiteName: suiteName)
                defaults?.removePersistentDomain(forName: suiteName)
                defaults?.synchronize()
            }
        }

        /// Both stores share one directory and drop() deletes the whole directory, so every store is closed
        /// before any is dropped; otherwise the first drop deletes the second store's file while it is open.
        func deleteCoreDataDatabases() {
            let stores: [(String, CoreDataServiceProtocol)] = [
                ("UserData", UserDataStorageFacade.shared.databaseService),
                ("SubstrateData", SubstrateDataStorageFacade.shared.databaseService)
            ]

            for (name, service) in stores {
                do {
                    try service.close()
                } catch {
                    logger.error("Failed to close \(name): \(error)")
                }
            }

            for (name, service) in stores {
                do {
                    try dropClosed(service)
                } catch {
                    logger.error("Failed to wipe \(name): \(error)")
                }
            }
        }

        /// Any access reopens a closed store, so one that was touched after the close is closed again.
        func dropClosed(_ service: CoreDataServiceProtocol) throws {
            do {
                try service.drop()
            } catch CoreDataServiceError.unexpectedDropWhenOpen {
                try service.close()
                try service.drop()
            }
        }

        func clearSDKCaches() async {
            await KingfisherManager.shared.cache.clearCache()
        }
    }
#endif
