import Foundation
import SubstrateSdk
import HandoffService
import Individuality
import SDKLogger
import ChainRegistry

extension ServiceCoordinator {
    static func createAttachmentUploadService(
        bulletInManager: any AllowanceManaging<AccountId>
    ) -> AttachmentUploadingServicing {
        let chainRegistry = ChainRegistryFacade.sharedRegistry
        let hopNodeProvider = HOPNodeProvider(chainRegistry: chainRegistry)
        let loaderFactory = HOPFileLoaderFactory(logger: Logger.shared)

        return MixnetUploadService(
            loaderFactory: loaderFactory,
            storageFacade: UserDataStorageFacade.shared,
            uploadContextFactory: UploadFileContextFactory.create(nodeProvider: hopNodeProvider),
            senderProvider: AttachmentsSenderProvider(),
            allowanceManager: bulletInManager
        )
    }

    static func createAttachmentDownloadService() -> AttachmentDownloadingServicing {
        let loaderFactory = HOPFileLoaderFactory(logger: Logger.shared)
        let hopNodeProvider = HOPNodeProvider(chainRegistry: ChainRegistryFacade.sharedRegistry)

        return MixnetDownloadService(
            loaderFactory: loaderFactory,
            hopNodeProvider: hopNodeProvider,
            storageFacade: UserDataStorageFacade.shared,
            attachmentsStore: AttachmentStore.dowloads(),
            downloadContextFactory: DownloadFileContextFactory.create()
        )
    }
}
