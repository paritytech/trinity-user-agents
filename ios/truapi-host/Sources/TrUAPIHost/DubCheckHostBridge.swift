import Foundation

/// Reads the People chain for the check of the stack's DUB before a username
/// claim. Pass it to
/// ``BundledStack/checkDubForClaim(databaseDirectory:services:people:)``.
public protocol DubCheckHostBridge: AnyObject, Sendable {
    /// The raw SCALE value People stores under `key`, or `nil` when it stores
    /// none. Throws when People cannot be read.
    func peopleStorage(key: Data) async throws -> Data?
}

public extension BundledStack {
    /// Checks the stack's DUB before a username claim and returns the attester
    /// to claim with. Pass the services the app took from
    /// `launchServices(databaseDirectory:)` and the same database directory.
    /// ``checkStackDubForClaim(stack:databaseDirectory:services:callbacks:)``
    /// describes the check and each `DubCheckError` it throws.
    func checkDubForClaim(
        databaseDirectory: String,
        services: StackServices,
        people: DubCheckHostBridge
    ) async throws -> Data {
        try await checkStackDubForClaim(
            stack: self,
            databaseDirectory: databaseDirectory,
            services: services,
            callbacks: DubCheckCallbackAdapter(people: people)
        )
    }
}

/// Fetches the attester of the stack's DUB, and reads People through the
/// host's ``DubCheckHostBridge``.
final class DubCheckCallbackAdapter: NativeDubCheckCallbacks, Sendable {
    private let people: DubCheckHostBridge
    private let client = StackHTTPClient()

    init(people: DubCheckHostBridge) {
        self.people = people
    }

    func fetchStackDescriptor(request: StackFetchRequest) async throws -> StackFetchResponse {
        try await client.fetch(request)
    }

    func peopleStorage(key: Data) async throws -> Data? {
        do {
            return try await people.peopleStorage(key: key)
        } catch {
            throw HostRejection.Rejected(reason: hostRejectionReason(error))
        }
    }
}
