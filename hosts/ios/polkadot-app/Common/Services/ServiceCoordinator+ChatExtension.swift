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
        truapiRuntimeProvider: TrUAPIHostRuntimeProviding,
        spaFlowState: SPAFlowState,
        productFileProvider: any ChatProductFileProviding,
        pocket: ProductPocketService
    ) -> ChatExtensionsRegistering {
        let productRepositoryFactory = ProductRepositoryFactory()

        let botFactory = ProductBotFactory(
            productFileProvider: productFileProvider,
            runtimeProvider: truapiRuntimeProvider,
            workers: { pocket.workers },
            productImages: spaFlowState.productImages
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
        // Build the shared runtime first so the chat store handle is installed before the placer
        // writes a room.
        Task {
            _ = try? truapiRuntimeProvider.sharedRuntime()
            await HostPlacedRoomPlacer().placeRooms()
        }

        return registry
    }
}
