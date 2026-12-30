import Keystore_iOS
import UIKit

@MainActor
enum StackImportModuleFactory {
    static func createPresenter() -> StackImportPresenter {
        let interactor = StackImportInteractor(
            running: TrUAPIBundledStack.loaded,
            importer: StackImporter(),
            settings: SettingsManager.shared,
            reminders: .makeDefault(),
            logger: Logger.shared
        )
        let presenter = StackImportPresenter(
            interactor: interactor,
            wireframe: StackImportWireframe(application: .shared, logger: Logger.shared)
        )
        interactor.presenter = presenter

        return presenter
    }
}
