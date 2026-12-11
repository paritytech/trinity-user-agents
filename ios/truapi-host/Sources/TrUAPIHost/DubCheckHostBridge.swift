import Foundation

/// Reads the stack's People chain for the check of the stack's DUB before a
/// username claim. Pass it to ``StackServices/checkDubForClaim(people:)``.
public protocol DubCheckHostBridge: AnyObject, Sendable {
    /// The raw SCALE value People stores under `key`, or `nil` when it stores
    /// none. Throws when People cannot be read.
    func peopleStorage(key: Data) async throws -> Data?
}

public extension StackServices {
    /// The attester a username claim names, once the core's check of the
    /// stack's DUB passed. The package asks the DUB for its attester with
    /// URLSession, and the core reads that attester's attestations through
    /// `people`.
    ///
    /// Throws `DubCheckError.OutOfService` when People holds none, as after
    /// a wipe, so People would refuse the claim. Throws
    /// `DubCheckError.Unreachable` when the DUB cannot be reached or names no
    /// attester. People that cannot be read does not stop the claim.
    func checkDubForClaim(people: DubCheckHostBridge) async throws -> Data {
        try await checkStackDubForClaim(services: self, callbacks: DubCheckCallbackAdapter(people: people))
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
