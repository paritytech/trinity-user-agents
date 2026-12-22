import Foundation
import Products
import KeyDerivation
import SubstrateSdk
import Individuality
import SubstrateStorageQuery
import Operation_iOS
import ChainRegistry

extension ServiceCoordinator {
    @MainActor
    static func createChatExtensionsRegistry(
        spaFlowState: SPAFlowState,
        productFileProvider: any ChatProductFileProviding,
        runtimeProvider: any ProductWorkerRuntimeProviding,
        contexts: ProductWorkerContexts,
        materialsFaceFactory: MaterialsFaceFactory?
    ) -> ChatExtensionsRegistering {
        let productRepositoryFactory = ProductRepositoryFactory()

        let botFactory = ProductBotFactory(
            productFileProvider: productFileProvider,
            runtimeProvider: runtimeProvider,
            contexts: contexts,
            productImages: spaFlowState.productImages,
            materialsFaceFactory: materialsFaceFactory
        )

        let productBotProvider = ProductBotProvider(
            productProvider: productRepositoryFactory.createProvider(),
            botFactory: botFactory,
            contentLoader: spaFlowState.contentLoader
        )

        let registry = MainActor.assumeIsolated {
            ChatExtensionsRegistry.createDefault(
                productBotProvider: productBotProvider
            )
        }

        // Detached from the registry: the row is the host's own, drawn before the product runs.
        // It gives up rather than waiting forever, so a second assembly leaves no task behind.
        Task { await HostPlacedRoomPlacer().placeRooms() }

        return registry
    }
}
