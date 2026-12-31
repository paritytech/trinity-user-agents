import Foundation
import Keystore_iOS

extension ChatExtensionsRegistry {
    @MainActor static func createDefault(
        productBotProvider: ProductBotProviding
    ) -> ChatExtensionsRegistering {
        let storageFacade = UserDataStorageFacade.shared

        let extensionStore = ChatExtensionStore(
            staticExtensions: [],
            productBotProvider: productBotProvider
        )

        let registry = ChatExtensionsRegistry(
            extensionStore: extensionStore,
            storageFacade: storageFacade,
            settingsManager: StackSettingsManager.shared
        )

        return registry
    }
}
