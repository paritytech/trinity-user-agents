import struct TrUAPIHost.ProductId
import Testing
import Foundation
import AsyncExtensions
@testable import Coinage

struct IncomingPaymentServiceTests {
    /// Inert denomination context — the claim stubs ignore it; it only exists to drive `setup(with:)`.
    private static let denomination = DenominationBreakdownContext(
        unit: 1,
        precision: 10,
        maxExponent: 0,
        minExponent: 0
    )

    /// The group of the second active payment that `makeDrivingService(withBarrier: true)` seeds.
    private static let barrierGroupId = "top up:prod.dot:barrier"

    private func makeService(
        store: InMemoryIncomingPaymentStore,
        secretStore: InMemoryIncomingPaymentSecretStore = InMemoryIncomingPaymentSecretStore(),
        resolver: StubSourceResolver = StubSourceResolver(),
        acknowledger: StubAcknowledger = StubAcknowledger()
    ) -> IncomingPaymentService {
        IncomingPaymentService(
            store: store,
            secretStore: secretStore,
            sourceResolver: resolver,
            paymentContext: IncomingPaymentContext(logger: StubLogger()),
            claimCoinsService: StubClaimCoinsService(),
            claimAssetService: StubClaimAssetService(),
            verdictResolver: StubGroupVerdictResolver(verdict: .notClaimed),
            acknowledger: acknowledger,
            instanceId: 0,
            logger: StubLogger()
        )
    }

    @Test func acceptRejectsZeroAmount() async throws {
        let store = InMemoryIncomingPaymentStore()
        let secretStore = InMemoryIncomingPaymentSecretStore()
        let service = makeService(store: store, secretStore: secretStore)

        await #expect {
            try await service.accept(
                amount: 0,
                descriptor: .coins(secretKeys: [Data([0x01])]),
                paymentId: "p1",
                productId: try! ProductId("prod.dot")
            )
        } throws: { ($0 as? IncomingPaymentError) == .invalidAmount }
        #expect(store.payment(for: "top up:prod.dot:p1") == nil)
        #expect(!secretStore.hasDescriptor(for: "top up:prod.dot:p1"))
    }

    @Test func acceptFailsWhenBusyCheckCannotReadSecrets() async throws {
        let active = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [active])
        let secretStore = InMemoryIncomingPaymentSecretStore()
        secretStore.fetchError = InMemoryIncomingPaymentSecretStore.Failure()
        let service = makeService(store: store, secretStore: secretStore)

        await #expect {
            try await service.accept(
                amount: 50,
                descriptor: .coins(secretKeys: [Data([0x05])]),
                paymentId: "p2",
                productId: try! ProductId("prod.dot")
            )
        } throws: { Self.isUnknown($0) }
        #expect(store.payment(for: "top up:prod.dot:p2") == nil)
    }

    @Test func acceptPersistsRecordAndSecret() async throws {
        let store = InMemoryIncomingPaymentStore()
        let secretStore = InMemoryIncomingPaymentSecretStore()
        let service = makeService(store: store, secretStore: secretStore)

        try await service.accept(
            amount: 100,
            descriptor: .coins(secretKeys: [Data([0x01])]),
            paymentId: "p1",
            productId: try! ProductId("prod.dot")
        )

        let saved = try #require(store.payment(for: "top up:prod.dot:p1"))
        #expect(saved.amount == 100)
        #expect(saved.outcome == nil)
        #expect(saved.groupId == "top up:prod.dot:p1")
        #expect(secretStore.hasDescriptor(for: "top up:prod.dot:p1"))
    }

    @Test func acceptRejectsDuplicateGroupId() async throws {
        let existing = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [existing])
        let service = makeService(store: store)

        await #expect {
            try await service.accept(
                amount: 100,
                descriptor: .coins(secretKeys: [Data([0x01])]),
                paymentId: "p1",
                productId: try! ProductId("prod.dot")
            )
        } throws: { ($0 as? IncomingPaymentError) == .alreadyExists }
    }

    @Test func acceptRejectsBusySource() async throws {
        let active = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [active])
        let secretStore = InMemoryIncomingPaymentSecretStore(
            seed: ["top up:prod.dot:p1": .coins(secretKeys: [Data([0x05])])]
        )
        let service = makeService(store: store, secretStore: secretStore)

        await #expect {
            try await service.accept(
                amount: 50,
                descriptor: .coins(secretKeys: [Data([0x05])]),
                paymentId: "p2",
                productId: try! ProductId("prod.dot")
            )
        } throws: { ($0 as? IncomingPaymentError) == .sourceBusy }
    }

    @Test func sameProductAccountPathIsBusy() async throws {
        let active = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [active])
        let secretStore = InMemoryIncomingPaymentSecretStore(
            seed: ["top up:prod.dot:p1": .productAccount(derivationPath: "//product//prod/0x1")]
        )
        let service = makeService(store: store, secretStore: secretStore)

        await #expect {
            try await service.accept(
                amount: 50,
                descriptor: .productAccount(derivationPath: "//product//prod/0x1"),
                paymentId: "p2",
                productId: try! ProductId("prod.dot")
            )
        } throws: { ($0 as? IncomingPaymentError) == .sourceBusy }
    }

    @Test func differentProductAccountPathsAreNotBusy() async throws {
        // The path embeds the product, so another product's account at the same index is other money.
        let active = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prodA.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [active])
        let secretStore = InMemoryIncomingPaymentSecretStore(
            seed: ["top up:proda.dot:p1": .productAccount(derivationPath: "//product//prodA/0x1")]
        )
        let service = makeService(store: store, secretStore: secretStore)

        try await service.accept(
            amount: 50,
            descriptor: .productAccount(derivationPath: "//product//prodB/0x1"),
            paymentId: "p1",
            productId: try! ProductId("prodB.dot")
        )
        #expect(store.payment(for: "top up:prodb.dot:p1") != nil)
    }

    @Test func busyCheckSkipsCorruptedSecrets() async throws {
        // A payment whose secret no longer decodes can never claim, so it holds nothing busy and must
        // not block every future accept.
        let active = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: [active])
        let secretStore = InMemoryIncomingPaymentSecretStore()
        secretStore.corruptedGroupIds = ["top up:prod.dot:p1"]
        let service = makeService(store: store, secretStore: secretStore)

        try await service.accept(
            amount: 50,
            descriptor: .coins(secretKeys: [Data([0x05])]),
            paymentId: "p2",
            productId: try! ProductId("prod.dot")
        )
        #expect(store.payment(for: "top up:prod.dot:p2") != nil)
    }

    @Test func settledSourceIsNotBusy() async throws {
        let done = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: .claimed
        )
        // A settled payment has no live secret — it was wiped on settle.
        let store = InMemoryIncomingPaymentStore(seed: [done])
        let service = makeService(store: store)

        // Reusing a source whose only prior payment is terminal is allowed.
        try await service.accept(
            amount: 50,
            descriptor: .coins(secretKeys: [Data([0x06])]),
            paymentId: "p2",
            productId: try! ProductId("prod.dot")
        )
        #expect(store.payment(for: "top up:prod.dot:p2") != nil)
    }

    @Test func acceptRejectsInvalidSource() async throws {
        let store = InMemoryIncomingPaymentStore()
        let service = makeService(store: store, resolver: StubSourceResolver(shouldFail: true))

        await #expect {
            try await service.accept(
                amount: 10,
                descriptor: .privateKey(secretKey: Data([0x00])),
                paymentId: "p1",
                productId: try! ProductId("prod.dot")
            )
        } throws: { Self.isInvalidSource($0) }
    }

    @Test func rejectedAcceptLeavesNoSecretBehind() async throws {
        let store = InMemoryIncomingPaymentStore()
        let secretStore = InMemoryIncomingPaymentSecretStore()
        let service = makeService(
            store: store,
            secretStore: secretStore,
            resolver: StubSourceResolver(shouldFail: true)
        )

        _ = try? await service.accept(
            amount: 10,
            descriptor: .privateKey(secretKey: Data([0x00])),
            paymentId: "p1",
            productId: try! ProductId("prod.dot")
        )
        #expect(!secretStore.hasDescriptor(for: "top up:prod.dot:p1"))
    }

    @Test func acceptMapsUnexpectedFailureToUnknown() async throws {
        let store = InMemoryIncomingPaymentStore()
        store.fetchError = InMemoryIncomingPaymentStore.Failure()
        let service = makeService(store: store)

        await #expect {
            try await service.accept(
                amount: 10,
                descriptor: .coins(secretKeys: [Data([0x07])]),
                paymentId: "p1",
                productId: try! ProductId("prod.dot")
            )
        } throws: { Self.isUnknown($0) }
    }

    @Test func coldSubscribeReturnsStoredVerdictExactly() async throws {
        let settled = IncomingPayment(
            paymentId: "p1",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: Date(),
            outcome: .claimedPartially(actualClaimed: 42)
        )
        let store = InMemoryIncomingPaymentStore(seed: [settled])
        let service = makeService(store: store)

        let stream = try await service.subscribeStatus(for: "p1", productId: try! ProductId("prod.dot"))
        var observed: IncomingPaymentStatus?
        for try await status in stream {
            observed = status
            break
        }
        #expect(observed == .claimedPartially(actualClaimed: 42))
    }

    @Test func coldSubscribeToUnknownPaymentThrowsNotFound() async throws {
        let store = InMemoryIncomingPaymentStore()
        let service = makeService(store: store)

        await #expect {
            _ = try await service.subscribeStatus(for: "ghost", productId: try! ProductId("prod.dot"))
        } throws: { ($0 as? IncomingPaymentError) == .notFound("ghost") }
    }

    @Test(.timeLimit(.minutes(1)))
    func partialOutcomeIsAcknowledgedAndPersisted() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.claiming, .claimedPartially(claimed: 40)],
            acknowledger: acknowledger
        )

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { acknowledger.calls().count == 1 }
        await rig.service.throttle()

        let call = try #require(acknowledger.calls().first)
        #expect(call.outcome == .claimedPartially(actualClaimed: 40))
        #expect(call.requestedAmount == 100)
        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == .claimedPartially(actualClaimed: 40))
    }

    @Test(.timeLimit(.minutes(1)))
    func notClaimedKeepsAReadableSourceSecret() async throws {
        let rig = makeDrivingService(detections: [.notClaimed])

        #expect(rig.secretStore.hasDescriptor(for: "top up:prod.dot:p"))

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.store.payment(for: "top up:prod.dot:p")?.outcome == .notClaimed }
        await rig.service.throttle()

        #expect(rig.secretStore.hasDescriptor(for: "top up:prod.dot:p"))
        #expect(rig.secretStore.removedGroupIds().isEmpty)
    }

    /// The other half of the same rule: a verdict that says where the funds went does retire the key.
    @Test(.timeLimit(.minutes(1)))
    func settleWipesSourceSecretOnceClaimed() async throws {
        let rig = makeDrivingService(detections: [.claimed(amount: 100, finalized: true)])

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.store.payment(for: "top up:prod.dot:p")?.outcome == .claimed }
        await rig.service.throttle()

        #expect(!rig.secretStore.hasDescriptor(for: "top up:prod.dot:p"))
        #expect(rig.secretStore.removedGroupIds() == ["top up:prod.dot:p"])
    }

    @Test(.timeLimit(.minutes(1)))
    func unreadableSecretLeavesPaymentActive() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.notClaimed],
            acknowledger: acknowledger,
            withBarrier: true,
            durabilityVerdict: .failure(StubGroupVerdictResolver.Unobservable())
        )
        rig.secretStore.unreadableGroupIds = ["top up:prod.dot:p"]

        await rig.service.setup(with: Self.denomination)
        try await rig.verdictResolver.waitUntilAsked(about: Self.barrierGroupId)
        await rig.service.throttle()

        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == nil)
        #expect(rig.store.settledGroupIds().isEmpty)
        #expect(acknowledger.calls().isEmpty)
        #expect(rig.secretStore.removedGroupIds().isEmpty)
        #expect(rig.verdictResolver.askedGroupIds() == [Self.barrierGroupId])
    }

    @Test(.timeLimit(.minutes(1)))
    func lostSecretSettlesFromDurabilityGroup() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.claimed(amount: 100, finalized: true)],
            acknowledger: acknowledger,
            secretPresent: false,
            durabilityVerdict: .success(.claimedPartially(claimed: 40))
        )

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.store.payment(for: "top up:prod.dot:p")?.outcome != nil }
        await rig.service.throttle()

        #expect(rig.verdictResolver.askedGroupIds() == ["top up:prod.dot:p"])
        #expect(rig.claim.retryUntil() == nil)
        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == .claimedPartially(actualClaimed: 40))
        #expect(acknowledger.calls().map(\.outcome) == [.claimedPartially(actualClaimed: 40)])
    }

    @Test(.timeLimit(.minutes(1)))
    func lostSecretWithUnobservableGroupLeavesPaymentActive() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.notClaimed],
            acknowledger: acknowledger,
            secretPresent: false,
            withBarrier: true,
            durabilityVerdict: .failure(StubGroupVerdictResolver.Unobservable())
        )

        await rig.service.setup(with: Self.denomination)
        try await rig.verdictResolver.waitUntilAsked(about: Self.barrierGroupId)
        await rig.service.throttle()

        #expect(rig.verdictResolver.askedGroupIds() == ["top up:prod.dot:p", Self.barrierGroupId])
        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == nil)
        #expect(acknowledger.calls().isEmpty)
    }

    @Test(.timeLimit(.minutes(1)))
    func unpersistedVerdictKeepsSecretAndDoesNotAcknowledge() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.notClaimed],
            acknowledger: acknowledger,
            withBarrier: true,
            durabilityVerdict: .failure(StubGroupVerdictResolver.Unobservable())
        )
        rig.store.settleError = InMemoryIncomingPaymentStore.Failure()

        await rig.service.setup(with: Self.denomination)
        try await rig.verdictResolver.waitUntilAsked(about: Self.barrierGroupId)
        await rig.service.throttle()

        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == nil)
        #expect(rig.secretStore.hasDescriptor(for: "top up:prod.dot:p"))
        #expect(rig.secretStore.removedGroupIds().isEmpty)
        #expect(acknowledger.calls().isEmpty)
    }

    @Test(.timeLimit(.minutes(1)))
    func corruptedSecretSettlesFromDurabilityGroup() async throws {
        let acknowledger = StubAcknowledger()
        let rig = makeDrivingService(
            detections: [.claimed(amount: 100, finalized: true)],
            acknowledger: acknowledger,
            durabilityVerdict: .success(.notClaimed)
        )
        rig.secretStore.corruptedGroupIds = ["top up:prod.dot:p"]

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.store.payment(for: "top up:prod.dot:p")?.outcome != nil }
        await rig.service.throttle()

        // Never re-run from a secret that will not read on any launch; settled from the ledger, and
        // the unreadable entry is wiped with the verdict.
        #expect(rig.claim.retryUntil() == nil)
        #expect(rig.verdictResolver.askedGroupIds() == ["top up:prod.dot:p"])
        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == .notClaimed)
        #expect(rig.secretStore.removedGroupIds() == ["top up:prod.dot:p"])
        #expect(acknowledger.calls().map(\.outcome) == [.notClaimed])
    }

    @Test(.timeLimit(.minutes(1)))
    func walletSourceIsClaimedThroughTheAssetService() async throws {
        let createdAt = Date(timeIntervalSince1970: 1_000_000)
        let assetClaim = StubClaimAssetService(detections: [.claiming, .claimed(amount: 100, finalized: true)])
        let rig = makeDrivingService(
            detections: [.notClaimed],
            createdAt: createdAt,
            descriptor: .privateKey(secretKey: Data(repeating: 0x05, count: 32)),
            instanceId: 7,
            assetClaim: assetClaim
        )

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.store.payment(for: "top up:prod.dot:p")?.outcome != nil }
        await rig.service.throttle()

        let call = try #require(assetClaim.calls().first)
        #expect(call.amount == 100)
        #expect(call.groupId == "top up:prod.dot:p")
        #expect(call.instanceId == 7)
        #expect(call.retryUntil == createdAt.addingTimeInterval(CoinageConstants.topUpRetryWindow))
        #expect(rig.claim.retryUntil() == nil)
        #expect(rig.store.payment(for: "top up:prod.dot:p")?.outcome == .claimed)
    }

    @Test(.timeLimit(.minutes(1)))
    func claimRetryWindowIsTheOperationsOwn() async throws {
        let createdAt = Date(timeIntervalSince1970: 1_000_000)
        let rig = makeDrivingService(detections: [.notClaimed], createdAt: createdAt)

        await rig.service.setup(with: Self.denomination)
        try await waitUntil { rig.claim.retryUntil() != nil }
        await rig.service.throttle()

        let retryUntil = try #require(rig.claim.retryUntil())
        #expect(retryUntil == createdAt.addingTimeInterval(CoinageConstants.topUpRetryWindow))
    }

    struct DrivingRig {
        let service: IncomingPaymentService
        let store: InMemoryIncomingPaymentStore
        let secretStore: InMemoryIncomingPaymentSecretStore
        let claim: StubClaimCoinsService
        let verdictResolver: StubGroupVerdictResolver
        let payment: IncomingPayment
    }

    /// A service wired to drive one seeded `(prod, p)` payment through a canned detection sequence to
    /// settlement: `detections` feed the coins claim, `assetClaim` answers a wallet `descriptor`.
    /// Without a secret the durability fallback answers `durabilityVerdict`. With `withBarrier`, a second
    /// active payment (`barrierGroupId`, no secret) queues behind `(prod, p)` at a capacity of one, so
    /// it is only asked about once `(prod, p)`'s run has finished.
    private func makeDrivingService(
        detections: [CoinageTransferDetection],
        acknowledger: StubAcknowledger = StubAcknowledger(),
        createdAt: Date = Date(),
        secretPresent: Bool = true,
        withBarrier: Bool = false,
        durabilityVerdict: Result<CoinageTransferDetection, Error> = .success(.notClaimed),
        descriptor: IncomingPaymentSourceDescriptor = .coins(secretKeys: [Data([0x01])]),
        instanceId: CoinageInstanceId = 0,
        assetClaim: StubClaimAssetService = StubClaimAssetService()
    ) -> DrivingRig {
        let payment = IncomingPayment(
            paymentId: "p",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: createdAt,
            outcome: nil
        )
        let barrier = IncomingPayment(
            paymentId: "barrier",
            productId: try! ProductId("prod.dot"),
            amount: 100,
            createdAt: createdAt.addingTimeInterval(1),
            outcome: nil
        )
        let store = InMemoryIncomingPaymentStore(seed: withBarrier ? [payment, barrier] : [payment])
        let secretStore = InMemoryIncomingPaymentSecretStore(
            seed: secretPresent ? ["top up:prod.dot:p": descriptor] : [:]
        )
        let claim = StubClaimCoinsService(detections: detections)
        let verdictResolver =
            switch durabilityVerdict {
            case let .success(verdict): StubGroupVerdictResolver(verdict: verdict)
            case let .failure(error): StubGroupVerdictResolver(error: error)
            }
        let service = IncomingPaymentService(
            store: store,
            secretStore: secretStore,
            sourceResolver: StubSourceResolver(),
            paymentContext: IncomingPaymentContext(maxConcurrent: withBarrier ? 1 : .max, logger: StubLogger()),
            claimCoinsService: claim,
            claimAssetService: assetClaim,
            verdictResolver: verdictResolver,
            acknowledger: acknowledger,
            instanceId: instanceId,
            logger: StubLogger()
        )
        return DrivingRig(
            service: service,
            store: store,
            secretStore: secretStore,
            claim: claim,
            verdictResolver: verdictResolver,
            payment: payment
        )
    }

    private func waitUntil(
        _ condition: @escaping () -> Bool,
        timeout: Duration = .seconds(100)
    ) async throws {
        let deadline = ContinuousClock.now.advanced(by: timeout)
        while ContinuousClock.now < deadline {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    private static func isInvalidSource(_ error: any Error) -> Bool {
        guard let error = error as? IncomingPaymentError, case .invalidSource = error else { return false }
        return true
    }

    private static func isUnknown(_ error: any Error) -> Bool {
        guard let error = error as? IncomingPaymentError, case .unknown = error else { return false }
        return true
    }
}
