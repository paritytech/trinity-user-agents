import Foundation
@testable import polkadot_app
import Operation_iOS
import CoreData

class UserDataStorageTestFacade: StorageFacadeProtocol {
    let databaseService: CoreDataServiceProtocol

    /// `.serial` by default; pass `CoreDataConcurrencyPolicy.app` for the reader and writer split the app runs.
    init(concurrencyMode: CoreDataConcurrencyMode = .serial) {
        let modelName = UserStorageParams.modelVersion.rawValue
        let subdirectory = UserStorageParams.modelDirectory
        let bundle = Bundle.main

        let omoURL = bundle.url(
            forResource: modelName,
            withExtension: "omo",
            subdirectory: subdirectory
        )

        let momURL = bundle.url(
            forResource: modelName,
            withExtension: "mom",
            subdirectory: subdirectory
        )

        let modelURL = omoURL ?? momURL

        let configuration = CoreDataServiceConfiguration(
            modelURL: modelURL!,
            storageType: .inMemory,
            concurrencyMode: concurrencyMode
        )

        databaseService = CoreDataService(configuration: configuration)
    }

    func createRepository<T, U>(
        filter: NSPredicate?,
        sortDescriptors: [NSSortDescriptor],
        mapper: AnyCoreDataMapper<T, U>
    ) -> CoreDataRepository<T, U>
        where T: Identifiable, U: NSManagedObject {
        CoreDataRepository(
            databaseService: databaseService,
            mapper: mapper,
            filter: filter,
            sortDescriptors: sortDescriptors
        )
    }
}
