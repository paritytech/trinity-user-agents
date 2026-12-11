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
    /// the DUB for its attester with URLSession, and the core reads that
    /// attester's attestations through `people`. People's answer counts only
    /// when `people` reads the People chain `services` names; People that
    /// cannot be read, or is another chain, does not stop the claim.
    ///
    /// When People holds no attestations, the core fetches this stack's
    /// descriptor before it refuses and keeps a newer copy in the core
    /// database in `databaseDirectory`. It throws
    /// `DubCheckError.RestartRequired` when the copy the next launch reads
    /// names another DUB or People chain, and `DubCheckError.OutOfService`
    /// otherwise. Throws `DubCheckError.Unreachable` when the DUB cannot be
    /// reached or names no attester.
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
