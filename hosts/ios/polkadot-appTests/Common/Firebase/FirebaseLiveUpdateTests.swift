import FirebaseRemoteConfig
import StructuredConcurrency
import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Firebase live updates", .timeLimit(.minutes(1)))
@MainActor
struct FirebaseLiveUpdateTests {
    private let firebase = TestFirebaseConfig()
    private let store = CoreRemoteConfigStore.open(storage: nil)
    private let provider = AppConfigProvider()

    @Test("A flag alone reaches Rust without another fetch or app config publication")
    func flagOnly() async throws {
        let facade = try await start()
        var configs = facade.remoteConfigStream().makeAsyncIterator()
        #expect(try await configs.next()?.appUpdate.minimumBuild == 120)
        firebase.values["materials_enabled"] = "true"
        await firebase.notify()
        #expect(store.isOn(.materialsEnabled))
        firebase.values["unknown_key"] = "true"
        await firebase.notify()
        await firebase.notify()

        firebase.values["app_update_minimum_build_ios"] = "135"
        await firebase.notify()
        #expect(try await configs.next()?.appUpdate.minimumBuild == 135)
        #expect(provider.getRemoteConfig()?.appUpdate.minimumBuild == 135)
        #expect(firebase.fetchCount == 1)
    }

    @Test("Repairing an invalid configuration makes the app ready for chain sync")
    func repairInvalidConfig() async throws {
        let facade = makeFacade()
        firebase.values.removeValue(forKey: "coinage_instance_id")
        facade.fetchRemoteConfigValues()
        await #expect(throws: polkadot_app.RemoteConfigError.invalidConfig) {
            _ = try await facade.asyncWaitRemoteConfig()
        }
        #expect(!facade.hasAppliedConfig)
        firebase.values["coinage_instance_id"] = "1"
        await firebase.notify()
        #expect(try await facade.asyncWaitRemoteConfig().coinageInstanceId == 1)
        #expect(facade.hasAppliedConfig)
    }

    @Test("Failed activation preserves the last good config and the listener can recover")
    func activationFailure() async throws {
        let facade = try await start()
        firebase.values["app_update_minimum_build_ios"] = "135"
        firebase.onActivate = { throw CancellationError() }
        await firebase.notify()
        #expect(store.number(.appUpdateMinimumBuildIos) == 120)
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 120)
        firebase.onActivate = nil
        await firebase.notify()
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 135)
    }

    @Test("An update arriving during a fetch or live activation is still applied", arguments: [true, false])
    func overlappingUpdates(duringFetch: Bool) async throws {
        let facade = try await start()
        let pause = ActivationPause()
        firebase.onActivate = pause.wait
        let first = Task {
            if duringFetch {
                facade.fetchRemoteConfigValues()
            } else {
                await firebase.notify()
            }
        }
        try await pause.started.get()
        firebase.onActivate = nil
        firebase.values["app_update_minimum_build_ios"] = "135"
        let received = AsyncValue<Void>()
        firebase.onNotify = { await received.signal() }
        let second = Task { await firebase.notify() }
        try await received.get()
        await pause.resume.signal()
        await first.value
        await second.value
        #expect(firebase.activationCount == 3)
        #expect(firebase.fetchCount == (duringFetch ? 2 : 1))
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 135)
    }

    @Test("A live update cannot satisfy a factory reset that requires a fresh fetch")
    func reset() async throws {
        let facade = try await start()
        facade.discardAppliedConfig()
        firebase.values["app_update_minimum_build_ios"] = "135"
        await firebase.notify()
        #expect(provider.getRemoteConfig()?.appUpdate.minimumBuild == 120)
        facade.fetchRemoteConfigValues()
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 135)
        #expect(firebase.fetchCount == 2)
        #expect(firebase.listenerCount == 1)
    }

    @Test("A fetch started before factory reset cannot replace the fresh fetch or sync into cleared stores")
    func resetDuringFetch() async throws {
        let facade = try await start()
        let pause = ActivationPause()
        firebase.onActivate = pause.wait
        facade.fetchRemoteConfigValues()
        try await pause.started.get()
        facade.discardAppliedConfig()
        firebase.values["app_update_minimum_build_ios"] = "135"
        firebase.onActivate = nil
        facade.fetchRemoteConfigValues()
        #expect(!facade.hasAppliedConfig)
        await pause.resume.signal()
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 135)
        #expect(firebase.fetchCount == 3)
        #expect(facade.hasAppliedConfig)
    }

    @Test("A failed first sync leaves the listener off until retry succeeds")
    func firstSyncFailure() async throws {
        let facade = makeFacade()
        firebase.onActivate = { throw FirebaseRemoteConfig.RemoteConfigError(.throttled) }
        facade.fetchRemoteConfigValues()
        await #expect(throws: polkadot_app.RemoteConfigError.invalidConfig) {
            _ = try await facade.asyncWaitRemoteConfig()
        }
        #expect(firebase.listenerCount == 0)
        firebase.onActivate = nil
        facade.fetchRemoteConfigValues()
        #expect(try await facade.asyncWaitRemoteConfig().appUpdate.minimumBuild == 120)
        #expect(firebase.listenerCount == 1)
    }

    private func makeFacade() -> FirebaseFacade {
        let service = FirebaseApplicationService(coreRemoteConfig: store, remoteConfig: firebase)
        return FirebaseFacade(
            firebaseService: service,
            appConfigProvider: provider,
            logger: nil,
            pathMonitor: MockNetworkPathMonitor()
        )
    }

    private func start() async throws -> FirebaseFacade {
        let facade = makeFacade()
        #expect(firebase.listenerCount == 0)
        facade.fetchRemoteConfigValues()
        _ = try await facade.asyncWaitRemoteConfig()
        #expect(firebase.listenerCount == 1)
        return facade
    }
}

private final class TestFirebaseConfig: FirebaseConfigSource {
    var values = [
        "identity_backend_url": "https://identity.example.org",
        "ipfs_gateway_url": "https://gateway.example.org",
        "dot_ns_config": #"{"resolverContractAddress":"0x01"}"#,
        "coinage_instance_id": "1",
        "app_update_minimum_build_ios": "120"
    ]
    private var active: [String: String] = [:]
    var onActivate: (() async throws -> Void)?
    var onNotify: (() async -> Void)?
    private var onUpdate: (@Sendable () async -> Void)?
    private(set) var listenerCount = 0
    private(set) var fetchCount = 0
    private(set) var activationCount = 0

    func setCustomSignals(_: [String: CustomSignalValue?]) async throws {}

    func fetchAndActivate() async throws -> RemoteConfigFetchAndActivateStatus {
        fetchCount += 1
        _ = try await activate()
        return .successFetchedFromRemote
    }

    func listenForUpdates(_ onUpdate: @escaping @Sendable () async -> Void) -> ConfigUpdateListenerRegistration {
        listenerCount += 1
        self.onUpdate = onUpdate
        return ConfigUpdateListenerRegistration()
    }

    func notify() async {
        await onNotify?()
        await onUpdate?()
    }

    func activate() async throws -> Bool {
        activationCount += 1
        let fetched = values
        try await onActivate?()
        active = fetched
        return true
    }

    func stringValue(forKey key: String) -> String? { active[key] }
}

private struct ActivationPause {
    let started = AsyncValue<Void>()
    let resume = AsyncValue<Void>()

    func wait() async throws {
        await started.signal()
        try await resume.get()
    }
}
