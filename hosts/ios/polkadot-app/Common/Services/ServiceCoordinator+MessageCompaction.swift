import Foundation

extension ServiceCoordinator {
    static func createCompactedMessageExpansionService(
        inboxService: ChatInboxServicing,
        logger: LoggerProtocol
    ) -> CompactedMessageExpansionServicing {
        let hopNodeProvider = HOPNodeProvider(chainRegistry: ChainRegistryFacade.sharedRegistry)
        let hopLoaderFactory = HOPFileLoaderFactory(logger: logger)

        let claimer = ChatMessageClaimer(
            nodeProvider: hopNodeProvider,
            loaderFactory: hopLoaderFactory,
            logger: logger
        )

        let context = CompactedMessageExpansionContext(logger: logger)

        return CompactedMessageExpansionService(
            claimer: claimer,
            messageProviderFactory: ChatMessageDataProviderFactory(),
            inboxService: inboxService,
            contactsStorageService: ContactsLocalStorageService(
                storageFacade: UserDataStorageFacade.shared,
                logger: logger
            ),
            context: context,
            logger: logger
        )
    }
}
