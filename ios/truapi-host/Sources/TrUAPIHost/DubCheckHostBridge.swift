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
    /// The attester a username claim names, once the core's check of the DUB
    /// of `services` passed. `services` are those the app's own features took
    /// from `launchServices(databaseDirectory:)` at launch. The package asks
    /// the DUB for its attester, and fetches this stack's descriptor, with
    /// URLSession. The core reads People through `people`, and keeps a newer
    /// copy of the stack in the core database in `databaseDirectory`.
    ///
    /// Throws `DubCheckError.OutOfService` when People would refuse the
    /// claim, `DubCheckError.RestartRequired` when the app's next launch
    /// takes another DUB, or another People chain than the one that
    /// answered, and `DubCheckError.Unreachable` when the DUB cannot be
    /// reached or names no attester and the next launch keeps it. People that
    /// cannot be read, or a chain the stack does not name as People, does
    /// not stop the claim. Answers within 30 seconds of asking the DUB.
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
