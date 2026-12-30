import struct TrUAPIHost.ProductId
import CoreData
import Foundation
import Operation_iOS
import Products
import Testing

@testable import polkadot_app

extension CoreDataMapperTests {
    @Suite("ScheduledNotificationMapper")
    struct ScheduledNotificationMapperTests {
        @Test("the title and the request round-trip")
        func requestRoundTrip() async throws {
            let repo = UserDataStorageTestFacade().makeRepo(mapper: ScheduledNotificationMapper())
            let original = try ScheduledNotificationEntry(
                productId: ProductId("game.dot"),
                notificationId: .max,
                title: "Daily Dollar",
                request: .init(text: "Your card is ready", deeplink: "game.dot/card", scheduledAtMs: 2_000_000_000_000)
            )

            try await repo.saveOperation({ [original] }, { [] }).asyncExecute()

            #expect(try await repo.fetchAllOperation(with: .init()).asyncExecute() == [original])
        }

        /// Its text was never stored, so nothing can set it again.
        @Test("an entry stored before the request was kept migrates to one without a request")
        func entryFromTheModelWithoutARequest() throws {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: directory) }
            let storeURL = directory.appendingPathComponent(UserStorageParams.databaseName)
            let migrator = UserStorageMigrator(
                storeURL: storeURL,
                modelDirectory: UserStorageParams.modelDirectory,
                model: UserStorageParams.modelVersion,
                fileManager: .default
            )
            try withStore(at: storeURL, model: .version62, migrator) { context in
                let entity = NSEntityDescription.insertNewObject(
                    forEntityName: "CDScheduledNotification",
                    into: context
                )
                entity.setValuesForKeys(["identifier": "game.dot:7", "productId": "game.dot", "notificationId": 7])
                try context.save()
            }

            try migrator.migrate()

            try withStore(at: storeURL, model: UserStorageParams.modelVersion, migrator) { context in
                let entities = try context.fetch(CDScheduledNotification.fetchRequest())
                let entries = try entities.map(ScheduledNotificationMapper().transform)
                #expect(try entries == [.init(productId: ProductId("game.dot"), notificationId: 7)])
            }
        }
    }
}

private func withStore(
    at url: URL,
    model: UserStorageVersion,
    _ migrator: UserStorageMigrator,
    _ body: (NSManagedObjectContext) throws -> Void
) throws {
    let coordinator = NSPersistentStoreCoordinator(
        managedObjectModel: migrator.createManagedObjectModel(
            forResource: model.rawValue,
            modelDirectory: UserStorageParams.modelDirectory
        )
    )
    let store = try coordinator.addPersistentStore(
        ofType: NSSQLiteStoreType,
        configurationName: nil,
        at: url,
        options: [NSPersistentHistoryTrackingKey: true]
    )
    let context = NSManagedObjectContext(concurrencyType: .mainQueueConcurrencyType)
    context.persistentStoreCoordinator = coordinator
    try context.performAndWait { try body(context) }
    try coordinator.remove(store)
}
