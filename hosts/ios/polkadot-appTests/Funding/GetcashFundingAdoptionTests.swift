import Coinage
import Foundation
import os
import SubstrateSdk
import Testing
import TrUAPIHost
@testable import polkadot_app

/// Class suite: a fresh instance per test gives each test its own defaults
/// suite (safe under parallel execution); deinit removes the domain.
final class GetcashFundingAdoptionTests {
    private let defaults: UserDefaults
    private let suiteName: String
    private let core = MockGetcashFundingCore()

    private static let jobs = "io.polkadotapp.ProductStorage.getcash.dot.getsome.funding.jobs"
    private static let requests = "io.polkadotapp.ProductStorage.getcash.dot.getsome:requests"
    private static let foreign = "io.polkadotapp.ProductStorage.other.dot.theme"

    init() throws {
        suiteName = "io.polkadotapp.tests.getcash-adoption.\(UUID().uuidString)"
        defaults = try #require(UserDefaults(suiteName: suiteName))
        defaults.set("0x7b7d", forKey: Self.jobs)
        defaults.set("5b5d", forKey: Self.requests)
        defaults.set("01", forKey: Self.foreign)
    }

    deinit {
        defaults.removePersistentDomain(forName: suiteName)
    }

    @Test("the core is handed every value getcash stored, which are then removed")
    func handsOverAndRemoves() async throws {
        await adopt()

        let call = try #require(core.calls.first)
        #expect(core.calls.count == 1)
        #expect(call.providerId == (try ProductId("getcash.dot")))
        #expect(call.values == [
            ProductValue(key: "getsome.funding.jobs", value: Data("{}".utf8)),
            ProductValue(key: "getsome:requests", value: Data("[]".utf8))
        ])
        #expect(defaults.string(forKey: Self.jobs) == nil)
        #expect(defaults.string(forKey: Self.requests) == nil)
        #expect(defaults.string(forKey: Self.foreign) == "01")
    }

    @Test("the core is handed the top-ups and payments the app settled for getcash")
    func handsOverSettledRecords() async throws {
        await adopt()

        let history = try #require(core.histories.first)
        #expect(core.histories.count == 1)
        #expect(history.providerId == (try ProductId("getcash.dot")))
        #expect(history.topUps == MockGetcashRecords.topUps)
        #expect(history.payments == MockGetcashRecords.payments)
    }

    @Test("values stay for the next launch when the core did not take the history")
    func keepsValuesOnHistoryFailure() async {
        core.failHistory()

        await adopt()

        #expect(defaults.string(forKey: Self.jobs) == "0x7b7d")
    }

    @Test("a settled top-up credits its amount, what it claimed in part, or nothing")
    func mapsTopUps() throws {
        let productId = try ProductId("getcash.dot")
        let topUp = { (outcome: IncomingPaymentTerminalOutcome?) in
            SettledTopUp(payment: IncomingPayment(
                paymentId: "0a",
                productId: productId,
                amount: 100,
                createdAt: Date(timeIntervalSince1970: 1),
                outcome: outcome
            ))
        }

        #expect(topUp(.claimed) == SettledTopUp(id: "0a", amount: "100", startedAtMs: 1000, credited: "100"))
        #expect(topUp(.claimedPartially(actualClaimed: 40))?.credited == "40")
        #expect(topUp(.notClaimed)?.credited == "0")
        #expect(topUp(nil) == nil)
    }

    @Test("a settled payment pays what was delivered, or nothing when it failed")
    func mapsPayments() throws {
        let productId = try ProductId("getcash.dot")
        let destination = Data(repeating: 7, count: 32)
        let payment = { (stage: ExternalPayment.Stage, settled: Balance) in
            SettledPayment(payment: ExternalPayment(
                productId: productId,
                paymentId: "0d",
                amountInPlanks: 100,
                destination: destination,
                settledInPlanks: settled,
                stage: stage,
                createdAt: Date(timeIntervalSince1970: 1),
                updatedAt: Date(timeIntervalSince1970: 2)
            ))
        }

        #expect(payment(.completed, 100) == SettledPayment(
            id: "0d",
            amount: "100",
            destination: destination,
            createdAtMs: 1000,
            settledAtMs: 2000,
            paid: "100"
        ))
        #expect(payment(.partiallyCompleted, 90)?.paid == "90")
        #expect(payment(.failed, 0)?.paid == "0")
        #expect(payment(.offboardVouchers, 0) == nil)
    }

    @Test("values the core did not take stay for the next launch")
    func keepsValuesOnFailure() async {
        core.fail()

        await adopt()

        #expect(defaults.string(forKey: Self.jobs) == "0x7b7d")
        #expect(defaults.string(forKey: Self.requests) == "5b5d")
    }

    @Test("the core is left alone when getcash stored nothing")
    func nothingStored() async {
        defaults.removeObject(forKey: Self.jobs)
        defaults.removeObject(forKey: Self.requests)

        await adopt()

        #expect(core.calls.isEmpty)
    }

    @Test("a value that is not hex is neither handed over nor removed")
    func keepsUnreadableValue() async throws {
        let probed = "io.polkadotapp.ProductStorage.getcash.dot.getsome:probed"
        defaults.set("not hex", forKey: probed)

        await adopt()

        #expect(try #require(core.calls.first).values.map(\.key) == ["getsome.funding.jobs", "getsome:requests"])
        #expect(defaults.string(forKey: probed) == "not hex")
    }

    private func adopt() async {
        await GetcashFundingAdoption(defaults: defaults, records: MockGetcashRecords(), logger: MockLogger())
            .adoptStored(into: core)
    }
}

private struct MockGetcashRecords: GetcashRecordsProviding {
    static let topUps = [SettledTopUp(id: "0a", amount: "100", startedAtMs: 1000, credited: "100")]
    static let payments = [
        SettledPayment(
            id: "0d",
            amount: "100",
            destination: Data(repeating: 7, count: 32),
            createdAtMs: 1000,
            settledAtMs: 2000,
            paid: "90"
        )
    ]

    func settledTopUps(productId _: ProductId) async throws -> [SettledTopUp] { Self.topUps }
    func settledPayments(productId _: ProductId) async throws -> [SettledPayment] { Self.payments }
}

private final class MockGetcashFundingCore: GetcashFundingAdopting {
    struct Call {
        let providerId: ProductId
        let values: [ProductValue]
    }

    struct History {
        let providerId: ProductId
        let topUps: [SettledTopUp]
        let payments: [SettledPayment]
    }

    private struct State {
        var calls: [Call] = []
        var histories: [History] = []
        var fails = false
        var historyFails = false
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    var calls: [Call] { state.withLock(\.calls) }
    var histories: [History] { state.withLock(\.histories) }

    func fail() {
        state.withLock { $0.fails = true }
    }

    func failHistory() {
        state.withLock { $0.historyFails = true }
    }

    func adoptGetcashHistory(
        providerId: ProductId,
        topUps: [SettledTopUp],
        payments: [SettledPayment]
    ) async throws {
        let fails = state.withLock { state in
            state.histories.append(History(providerId: providerId, topUps: topUps, payments: payments))
            return state.historyFails
        }
        if fails { throw HostRejection.Rejected(reason: "unreadable") }
    }

    func adoptGetcashFunding(providerId: ProductId, values: [ProductValue]) async throws -> [String] {
        let fails = state.withLock { state in
            state.calls.append(Call(providerId: providerId, values: values))
            return state.fails
        }
        if fails { throw HostRejection.Rejected(reason: "no wallet is signed in") }
        return ["dot-assethub:1"]
    }
}
