import Foundation
import Testing
import ChainRegistry
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct BackgroundTaskBootstrapperTests {
    @Test func waitStartsSharedInitializerOnMainActor() async {
        let migrator = MockMigrator()
        let bootstrapper = makeBootstrapper(migrator: migrator)

        _ = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(migrator.migrateCallCount == 1)
        #expect(migrator.migratedOnMainThread)
    }

    @Test func readyForDashboardWhenConfigChainsTldAndUserAreInPlace() async {
        let bootstrapper = makeBootstrapper()

        let readiness = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(readiness == .dashboard)
    }

    @Test func notReadyWithoutATld() async {
        let bootstrapper = makeBootstrapper(tld: nil)

        let readiness = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(readiness == .tldUnavailable)
    }

    @Test func notReadyBeforeOnboardingFinishes() async {
        let bootstrapper = makeBootstrapper(destination: .usernameCheck)

        let readiness = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(readiness == .notOnboarded)
    }

    @Test func notReadyWithoutAppliedConfig() async {
        let bootstrapper = makeBootstrapper(appliedConfig: nil)

        let readiness = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(readiness == .configUnavailable)
    }

    @Test func notReadyWithoutTheStacksServices() async {
        let bootstrapper = makeBootstrapper(stackServices: nil)

        let readiness = await bootstrapper.waitWhenReady(deadline: .seconds(5))

        #expect(readiness == .configUnavailable)
    }
}

private extension BackgroundTaskBootstrapperTests {
    static let validConfig = RemoteAppConfig(
        hasChains: true,
        paymentAsset: nil,
        appSharingUrl: nil,
        coinagePrivacyConfig: nil
    )

    func makeBootstrapper(
        migrator: MockMigrator = MockMigrator(),
        tld: String? = "dot",
        destination: RootDestination = .dashboard,
        appliedConfig: RemoteAppConfig? = Self.validConfig,
        stackServices: StackServices? = .stub
    ) -> BackgroundTaskBootstrapper {
        let chainRegistry = MockChainRegistry()
        chainRegistry.chainsOnSubscribe = [
            makeChain(id: AppConfig.Chains.chatChain),
            makeChain(id: AppConfig.Assets.mainAsset.chainId)
        ]

        let remoteConfigManager = MockRemoteConfigManager()
        let initializer = AppSharedInitializer(
            dependencies: AppSharedInitializerDependencies(
                migrator: migrator,
                chainRegistryClosure: { chainRegistry },
                remoteConfigManager: remoteConfigManager,
                chainRegistryConfigurator: MockChainRegistryConfigurator()
            ),
            logger: StubLogger()
        )

        return BackgroundTaskBootstrapper(
            dependencies: BackgroundTaskBootstrapDependencies(
                initializer: initializer,
                chainRegistryClosure: { chainRegistry },
                remoteConfigManager: remoteConfigManager,
                tldProvider: StubDotNsTldProvider(tld: tld),
                stackServices: StubStackServices(stackServices),
                appliedConfigReader: { appliedConfig },
                destinationResolver: MockDecisionResolver(destination: destination)
            ),
            clock: ContinuousClock(),
            logger: StubLogger()
        )
    }

    func makeChain(id: String) -> ChainModel {
        ChainModel(
            chainId: id,
            parentId: nil,
            name: id,
            assets: [],
            nodes: [],
            nodeSwitchStrategy: .roundRobin,
            addressPrefix: 0,
            explicitGenesisHash: nil,
            types: nil,
            icon: nil,
            options: nil,
            externalApis: nil,
            explorers: nil,
            order: 0,
            additional: nil,
            syncMode: .full
        )
    }
}
