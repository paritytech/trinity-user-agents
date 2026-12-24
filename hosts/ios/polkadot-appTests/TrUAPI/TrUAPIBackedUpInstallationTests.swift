import AsyncExtensions
import Coinage
import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import SubstrateSdk
import Testing
@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct TrUAPIBackedUpInstallationTests {
    /// The runtime is built before Coinage, so a product can ask for an installation first. It must
    /// get the backed-up one once Coinage arrives rather than a failure or a key under no backup.
    @Test
    func aRequestBeforeCoinageAttachesWaitsForTheBackedUpInstallation() async throws {
        let installation = try CoinageInstallationId(value: Data.randomOrError(of: CoinageInstallationId.sizeBytes))
        let backedUpInstallation = TrUAPIBackedUpInstallation()

        let pending = Task { try await backedUpInstallation.installationId() }
        backedUpInstallation.attach(FixedBackedUpInstallation(installation: installation))

        #expect(try await pending.value == installation.value)
    }

    /// The core never asks again, so an ask cut off by the end of a session must get the next session's answer.
    @Test
    func aRequestCutOffByADetachIsAnsweredByTheNextSession() async throws {
        let installation = try CoinageInstallationId(value: Data.randomOrError(of: CoinageInstallationId.sizeBytes))
        let backedUpInstallation = TrUAPIBackedUpInstallation()
        let unfinished = UnfinishedBackup()
        backedUpInstallation.attach(unfinished)

        let pending = Task { try await backedUpInstallation.installationId() }
        try await withTimeout(.hangGuard) { _ = await unfinished.asked.stream.first { _ in true } }
        backedUpInstallation.detach()
        backedUpInstallation.attach(FixedBackedUpInstallation(installation: installation))

        #expect(try await withTimeout(.hangGuard) { try await pending.value } == installation.value)
    }
}

/// A backup that does not complete while its session lasts.
private struct UnfinishedBackup: CoinageBackedUpInstallationProviding {
    let asked = AsyncStream<Void>.makeStream()
    private let never = AsyncStream<Void>.makeStream()

    func backedUpInstallation() async throws -> CoinageInstallationId {
        asked.continuation.yield()
        for await _ in never.stream {}
        throw CancellationError()
    }

    func subscribeAwaitingBackup() -> AnyAsyncSequence<Bool> {
        AsyncStream<Bool> { $0.finish() }.eraseToAnyAsyncSequence()
    }
}
