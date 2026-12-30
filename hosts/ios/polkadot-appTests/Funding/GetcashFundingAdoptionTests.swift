import Foundation
import os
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
        await GetcashFundingAdoption(defaults: defaults, logger: MockLogger()).adoptStored(into: core)
    }
}

private final class MockGetcashFundingCore: GetcashFundingAdopting {
    struct Call {
        let providerId: ProductId
        let values: [ProductValue]
    }

    private struct State {
        var calls: [Call] = []
        var fails = false
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    var calls: [Call] { state.withLock(\.calls) }

    func fail() {
        state.withLock { $0.fails = true }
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
