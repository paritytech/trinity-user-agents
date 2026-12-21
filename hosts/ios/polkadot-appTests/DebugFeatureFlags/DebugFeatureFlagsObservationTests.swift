import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Debug Remote Config updates", .timeLimit(.minutes(1)))
struct DebugFeatureFlagsObservationTests {
    @Test("An open list follows Firebase changes even while an override hides the new value")
    func refreshUnderOverride() async throws {
        let storage = try TestCoreStorage()
        let store = storage.open()
        let name = "app_update_minimum_build_ios"
        store.forwardRemoteValues { $0 == name ? "120" : nil }
        let presenter = await RecordingPresenter()
        var updates = presenter.updates.stream.makeAsyncIterator()
        let interactor = DebugFeatureFlagsInteractor(coreRemoteConfig: store, installationInfo: InstallationInfo())
        interactor.presenter = presenter
        interactor.setup()
        #expect(await updates.next() == store.states())

        interactor.save(value: .number(150), for: .appUpdateMinimumBuildIos)
        let edited = await updates.next()
        #expect(edited?.first { $0.name == name }?.overridden == .number(150))

        store.forwardRemoteValues { $0 == name ? "135" : nil }
        let refreshed = await updates.next()
        let row = refreshed?.first { $0.name == name }
        #expect(row?.remote == .number(135))
        #expect(row?.value == .number(150))

        interactor.save(value: .number(135), for: .appUpdateMinimumBuildIos)
        let reset = await updates.next()?.first { $0.name == name }
        #expect(reset?.value == .number(135))
        #expect(reset?.overridden == nil)
        #expect(storage.open().states().allSatisfy { $0.overridden == nil })
        withExtendedLifetime(interactor) {}
    }

    @Test("Clearing device overrides restores the open list without a new Firebase fetch")
    func clearDeviceOverrides() async throws {
        let storage = try TestCoreStorage()
        let store = storage.open()
        store.forwardRemoteValues { $0 == "app_update_minimum_build_ios" ? "120" : nil }
        let original = store.states()
        try store.setOverride(key: .appUpdateMinimumBuildIos, value: .number(135))
        try store.setOverride(key: .materialsEnabled, value: .bool(true))

        let presenter = await RecordingPresenter()
        var updates = presenter.updates.stream.makeAsyncIterator()
        let interactor = DebugFeatureFlagsInteractor(coreRemoteConfig: store, installationInfo: InstallationInfo())
        interactor.presenter = presenter
        interactor.setup()
        #expect(await updates.next() == store.states())

        interactor.clearOverrides()

        #expect(await updates.next() == original)
        #expect(storage.open().states().allSatisfy { $0.overridden == nil })
        withExtendedLifetime(interactor) {}
    }

    @Test("A rejected toggle restores the stored value and observation releases the screen")
    func rejectedToggle() async {
        let store = CoreRemoteConfigStore.open(storage: nil)
        store.forwardRemoteValues { $0 == "materials_enabled" ? "true" : nil }
        let presenter = await RecordingPresenter()
        var updates = presenter.updates.stream.makeAsyncIterator()
        weak var owner: DebugFeatureFlagsInteractor?
        do {
            let interactor = DebugFeatureFlagsInteractor(
                coreRemoteConfig: store,
                installationInfo: InstallationInfo(),
                logger: MockLogger()
            )
            owner = interactor
            interactor.presenter = presenter
            interactor.setup()
            let initial = await updates.next()
            interactor.save(value: .bool(false), for: .materialsEnabled)
            #expect(await updates.next() == initial)
            withExtendedLifetime(interactor) {}
        }
        #expect(owner == nil)
    }

    private final class RecordingPresenter: DebugFeatureFlagsInteractorOutputProtocol {
        let updates = AsyncStream<[CoreRemoteConfigState]>.makeStream()

        func didReceive(states: [CoreRemoteConfigState]) {
            updates.continuation.yield(states)
        }

        func didReceive(environment _: String) {}
        func didReceive(firebaseInstallationId _: String) {}
    }

    private final class InstallationInfo: FirebaseInstallationInfoProviding {
        let environment = "test"

        func firebaseInstallationId() async throws -> String { "test" }
    }
}
