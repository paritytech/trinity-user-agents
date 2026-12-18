@testable import polkadot_app
import DesignSystem
import Foundation
import PolkadotUI
import StructuredConcurrencyTestSupport
import Testing

/// One at a time: the name kept for root's claim screen is shared by the whole app.
@Suite(.serialized, .timeLimit(.minutes(1)))
@MainActor
struct MinimalOnboardingModuleTests {
    private let view = MinimalOnboardingViewSpy()
    private let observer = RecordingRootStateObserver()
    private let installation = RecordingInstallationSettler()
    private let themeStorage = RecordingThemeSelectionStorage()
    private let themeManager = MockThemeManager()
    private let clock = ManualClock()

    @Test("Continue makes the account for the name and number shown, then hands over to root")
    func continueMakesTheAccountShown() async {
        let claimer = RecordingUsernameClaimer()
        let presenter = makeModule(claimer: claimer)
        presenter.setup()
        await view.waitFor { $0.name == "quietotter" && $0.status == .available }

        presenter.proceed()

        #expect(await observer.waitForEvents(1) == [.claimedUsername])
        #expect(claimer.claims == [Username(name: "quietotter", digits: 7)])
        #expect(claimer.saves == claimer.claims)
        #expect(installation.settleCount == 1)
        #expect(themeStorage.selectedCount == 1)
        #expect(view.states.last?.creation == .running)
    }

    @Test("A number that is not free moves to a free one, but a typed one reads as taken without a second request")
    func onlyAGeneratedNumberMovesToAFreeOne() async {
        let network = ScriptedUsernameOperationFactory(defaultAnswer: .available(digits: [7, 8]))
        let presenter = makeModule(network: network, generator: ScriptedUsernameGenerator(names: [], digits: [50]))
        presenter.setup()
        let generated = await view.waitFor { $0.status == .available }
        #expect(generated.digits == 7)

        presenter.change(digits: 42)

        let typed = view.states.last
        #expect(typed?.digits == 42)
        #expect(typed?.status == .taken)
        #expect(typed?.canContinue == false)
        #expect(network.checkedNames.filter { $0 == generated.name }.count == 1)
    }

    @Test("A typed name is checked once typing pauses, and only the name left on screen")
    func typedNameWaitsForThePause() async {
        let network = ScriptedUsernameOperationFactory()
        let presenter = makeModule(network: network)
        presenter.setup()
        await view.waitFor { $0.status == .available }

        presenter.change(name: "fernmaple")
        presenter.change(name: "fernmaples")
        #expect(view.states.last?.status == .checking)
        #expect(view.states.last?.canContinue == false)

        await clock.resumeSleep(for: .milliseconds(380))

        await view.waitFor { $0.name == "fernmaples" && $0.status == .available }
        #expect(!network.checkedNames.contains("fernmaple"))
        #expect(network.checkedNames.filter { $0 == "fernmaples" }.count == 1)
    }

    @Test("A generated name the network finds taken is swapped for a free one without a word")
    func takenGeneratedNameIsSwapped() async {
        let network = ScriptedUsernameOperationFactory(answers: ["takenname": .taken])
        let presenter = makeModule(network: network, generator: ScriptedUsernameGenerator(names: ["takenname"]))
        presenter.setup()

        let settled = await view.waitFor { $0.status == .available }

        #expect(settled.name != "takenname")
        #expect(settled.landings == 1)
        #expect(!view.states.contains { $0.status == .taken })
    }

    @Test("When every name is taken, swapping stops after five in a row and the last one reads as taken")
    func swappingStopsAfterFive() async {
        let network = ScriptedUsernameOperationFactory(defaultAnswer: .taken)
        let presenter = makeModule(network: network)
        presenter.setup()

        let settled = await view.waitFor { $0.status == .taken }

        #expect(settled.landings == 5)
        #expect(settled.canContinue == false)
    }

    @Test("A name the network could not check still lets Continue ask again, which makes nothing when it fails")
    func uncheckedNameMakesNothing() async {
        let claimer = RecordingUsernameClaimer()
        let network = ScriptedUsernameOperationFactory(unreachable: ["quietotter"])
        let presenter = makeModule(network: network, claimer: claimer)
        presenter.setup()
        let failed = await view.waitFor { $0.status == .failed }
        #expect(failed.canContinue)

        presenter.proceed()

        await view.waitFor { $0.creation == .checkFailed }
        #expect(network.checkedNames.filter { $0 == "quietotter" }.count == 2)
        #expect(claimer.claims.isEmpty)
        #expect(observer.events.isEmpty)
    }

    @Test("After a failed claim the next try claims again, though the first try left its wallet on the device")
    func retryAfterFailedClaimClaimsAgain() async {
        let keys = FixedRootEntropyManager(hasEntropy: false)
        let claimer = RecordingUsernameClaimer(failures: 1) { keys.hasEntropy = true }
        let presenter = makeModule(claimer: claimer, entropyManager: keys)
        presenter.setup()
        await view.waitFor { $0.status == .available }

        presenter.proceed()
        let failed = await view.waitFor { $0.creation != .idle && $0.creation != .running }
        #expect(failed.creation == .failed(message: String(localized: .claimUsernameActionError)))
        #expect(failed.canContinue)

        presenter.proceed()

        #expect(await observer.waitForEvents(1) == [.claimedUsername])
        #expect(claimer.claims.count == 2)
        #expect(installation.settleCount == 1)
    }

    @Test(
        "With a wallet on the device or a backup in the cloud, Continue makes nothing and root goes on with the name",
        arguments: [(true, false), (false, true)]
    )
    func existingAccountLeavesTheClaimToRoot(hasWallet: Bool, hasBackup: Bool) async {
        let claimer = RecordingUsernameClaimer()
        let presenter = makeModule(
            claimer: claimer,
            entropyManager: FixedRootEntropyManager(hasEntropy: hasWallet),
            backupHelper: MockMnemonicBackupHelper(hasBackup: hasBackup)
        )
        presenter.setup()
        let shown = await view.waitFor { $0.status == .available }
        #expect(shown.canRecover == !hasWallet)

        presenter.proceed()

        #expect(await observer.waitForEvents(1) == [.selectedTheme])
        #expect(claimer.claims.isEmpty)
        #expect(themeStorage.selectedCount == 1)
        #expect(MinimalOnboardingDraft.takeUsername() == Username(name: "quietotter", digits: 7))
    }

    @Test("Without a claim to run on this screen, Continue leaves the account to root's claim screen with the name")
    func missingClaimLeavesTheAccountToRoot() async {
        let presenter = makeModule(claimer: nil)
        presenter.setup()
        await view.waitFor { $0.status == .available }

        presenter.proceed()

        #expect(await observer.waitForEvents(1) == [.selectedTheme])
        #expect(installation.settleCount == 0)
        #expect(MinimalOnboardingDraft.takeUsername() == Username(name: "quietotter", digits: 7))
    }

    @Test("The app wears the first theme as the screen opens, then each theme the line settles on")
    func themeFollowsTheLine() {
        let presenter = makeModule()
        presenter.setup()
        #expect(themeManager.mode == .app(.tokyo))

        presenter.change(theme: .hue(230, night: true))

        #expect(themeManager.mode == .app(.hue(230, night: true)))
    }
}

private extension MinimalOnboardingModuleTests {
    func makeModule(
        network: ScriptedUsernameOperationFactory = ScriptedUsernameOperationFactory(),
        generator: ScriptedUsernameGenerator = ScriptedUsernameGenerator(names: ["quietotter"]),
        claimer: RecordingUsernameClaimer? = RecordingUsernameClaimer(),
        entropyManager: FixedRootEntropyManager = FixedRootEntropyManager(hasEntropy: false),
        backupHelper: MockMnemonicBackupHelper = MockMnemonicBackupHelper(hasBackup: false)
    ) -> MinimalOnboardingPresenter {
        let interactor = MinimalOnboardingInteractor(
            dependencies: MinimalOnboardingInteractorDependencies(
                usernames: network,
                entropyManager: entropyManager,
                backupHelper: backupHelper,
                claimer: claimer,
                installation: installation,
                themeManager: themeManager,
                themeStorage: themeStorage
            ),
            logger: MockLogger()
        )
        let presenter = MinimalOnboardingPresenter(
            interactor: interactor,
            wireframe: MinimalOnboardingWireframe(observer: observer, recoveryObserver: observer),
            settings: MinimalOnboardingSettings(generator: generator, clock: clock),
            logger: MockLogger()
        )
        presenter.view = view
        return presenter
    }
}
