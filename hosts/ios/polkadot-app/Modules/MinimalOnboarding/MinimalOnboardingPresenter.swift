import DesignSystem
import Foundation
import PolkadotUI

struct MinimalOnboardingSettings {
    var initialTheme: ThemeSelection = .tokyo
    var minLength = UsernameMetadata.default.minLength
    /// How long typing pauses before a typed name is checked.
    var typingPause: Duration = .milliseconds(380)
    var generator: UsernameGenerating = RandomUsernameGenerator()
    var clock: any Clock<Duration> = ContinuousClock()
}

/// Every name is checked with the network. A name the person typed shows how the check goes. Generated names are
/// checked ahead, so the dice offers only free ones; a generated name found taken anyway is swapped
/// for another without a word. When the number shown is not among the free ones for the name, it moves to one that
/// is, unless the person typed that number: then the name reads as taken.
@MainActor
final class MinimalOnboardingPresenter {
    typealias State = MinimalOnboardingViewModel.State

    weak var view: MinimalOnboardingViewProtocol?

    private let interactor: MinimalOnboardingInteractorInputProtocol
    private let wireframe: MinimalOnboardingWireframeProtocol
    private let settings: MinimalOnboardingSettings
    private let logger: LoggerProtocol

    private var state = State(name: "", digits: 1)
    private var digitsTyped = false
    /// The free numbers for the last name the network answered about, so a typed number needs no second request.
    private var freeDigits: (name: String, digits: [Int])?
    /// Generated names the network has said are free, with their free numbers, for the dice.
    private var checkedNames: [(name: String, free: [Int])] = []
    /// Generated names swapped in a row for being taken, so a network that finds every name taken is not asked forever.
    private var swaps = 0
    private var checkTask: Task<Void, Never>?
    private var fillTask: Task<Void, Never>?
    private var continueTask: Task<Void, Never>?

    init(
        interactor: MinimalOnboardingInteractorInputProtocol,
        wireframe: MinimalOnboardingWireframeProtocol,
        settings: MinimalOnboardingSettings,
        logger: LoggerProtocol
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
        self.settings = settings
        self.logger = logger
    }
}

extension MinimalOnboardingPresenter: MinimalOnboardingPresenterProtocol {
    func setup() {
        interactor.apply(theme: settings.initialTheme)
        let canRecover = interactor.canRecoverAccount()
        update {
            $0 = State(name: settings.generator.name(), digits: settings.generator.digits(), canRecover: canRecover)
        }
        check()
        fillCheckedNames()
    }

    func change(name: String) {
        update {
            $0.creation = .idle
            $0.name = name
            $0.isGenerated = false
        }
        check()
    }

    func change(digits: Int) {
        digitsTyped = true
        update {
            $0.creation = .idle
            $0.digits = digits
        }
        if let known = freeDigits, known.name == state.name, state.name.count >= settings.minLength {
            checkTask?.cancel()
            settle(on: known.digits)
        } else {
            check()
        }
    }

    func change(theme: ThemeSelection) {
        interactor.apply(theme: theme)
    }

    func reroll() {
        digitsTyped = false
        swaps = 0
        update { $0.digits = settings.generator.digits() }
        swapGeneratedName()
    }

    /// Makes the account with the name and number shown, once the network has said they are free. The screen holds
    /// still until that is done or has failed; once it is done the next screen takes over, so the screen never
    /// leaves the creating state.
    func proceed() {
        guard state.canContinue else { return }
        let shown = (name: state.name, digits: state.digits)
        update { $0.creation = .running }
        if state.status != .available, state.status != .checking {
            check()
        }
        continueTask = Task { [weak self] in
            await self?.checkTask?.value
            await self?.create(name: shown.name, digits: shown.digits)
        }
    }

    func recover() {
        wireframe.showRecovery(from: view)
    }
}

extension MinimalOnboardingPresenter: MinimalOnboardingInteractorOutputProtocol {
    func authorizeUser(completion: @escaping AuthorizationCompletionBlock) {
        wireframe.authorize(animated: true, retriable: true, with: completion)
    }

    func didSaveUsername() {}

    func didChangeAccountCreation(inProgress _: Bool) {}
}

private extension MinimalOnboardingPresenter {
    static let checkedNamesWanted = 3
    static let swapLimit = 5
    /// Names found taken in a row before filling stops until the next name lands.
    static let fillMissLimit = 10

    func update(_ change: (inout State) -> Void) {
        var next = state
        change(&next)
        next.canContinue = canContinue(next)
        state = next
        view?.didReceive(state: next)
    }

    func canContinue(_ state: State) -> Bool {
        guard state.name.count >= settings.minLength, state.creation != .running else { return false }
        switch state.status {
        case .tooShort,
             .taken,
             .invalid:
            return false
        case .checking:
            return state.isGenerated
        case .idle,
             .available,
             .failed:
            return true
        }
    }

    /// A generated name goes on screen. With its free numbers already known it needs no check.
    func land(_ name: String, free: [Int]?) {
        update {
            $0.creation = .idle
            $0.isGenerated = true
            $0.name = name
            $0.landings += 1
        }
        if let free {
            checkTask?.cancel()
            checkTask = nil
            apply(.available(digits: free), for: name)
        } else {
            check()
        }
        fillCheckedNames()
    }

    /// Takes a checked name when there is one; without one, a new name that is checked once it lands.
    func swapGeneratedName() {
        guard !checkedNames.isEmpty else {
            land(settings.generator.name(), free: nil)
            return
        }
        let next = checkedNames.removeFirst()
        land(next.name, free: next.free)
    }

    /// Checks generated names one after another until enough are known free. It stops when the network fails, and
    /// starts again with the next name that lands.
    func fillCheckedNames() {
        guard fillTask == nil else { return }
        fillTask = Task { [weak self, interactor] in
            var misses = 0
            while misses < Self.fillMissLimit, let candidate = self?.nextCandidate() {
                guard let answer = try? await interactor.check(name: candidate), !Task.isCancelled else { break }
                if case let .available(free) = answer, !free.isEmpty {
                    self?.keep(candidate, free: free)
                    misses = 0
                } else {
                    misses += 1
                }
            }
            self?.fillTask = nil
        }
    }

    func nextCandidate() -> String? {
        guard checkedNames.count < Self.checkedNamesWanted else { return nil }
        let known = Set(checkedNames.map(\.name) + [state.name])
        var candidate = settings.generator.name()
        while known.contains(candidate) {
            candidate = settings.generator.name()
        }
        return candidate
    }

    func keep(_ candidate: String, free: [Int]) {
        guard candidate != state.name, !checkedNames.contains(where: { $0.name == candidate }) else { return }
        checkedNames.append((candidate, free))
    }

    /// A typed name is checked once the typing pauses, a generated one at once. A late answer about a name no longer
    /// shown is dropped.
    func check() {
        checkTask?.cancel()
        checkTask = nil
        guard state.name.count >= settings.minLength else {
            let minimum = settings.minLength
            update { $0.status = .tooShort(minimum: minimum) }
            return
        }
        update { $0.status = .checking }
        let name = state.name
        let pause = state.isGenerated ? .zero : settings.typingPause
        checkTask = Task { [weak self, interactor, clock = settings.clock] in
            if pause > .zero {
                try? await clock.sleep(for: pause)
            }
            guard !Task.isCancelled else { return }
            let answer = try? await interactor.check(name: name)
            guard !Task.isCancelled, let self, state.name == name else { return }
            apply(answer, for: name)
        }
    }

    func apply(_ answer: MinimalOnboardingNameCheck?, for name: String) {
        if state.isGenerated, let answer, Self.leavesNoNumber(answer), swaps < Self.swapLimit {
            swaps += 1
            swapGeneratedName()
            return
        }
        swaps = 0
        switch answer {
        case let .available(free):
            freeDigits = (name, free)
            settle(on: free)
        case .taken:
            update { $0.status = .taken }
        case .invalid:
            update { $0.status = .invalid }
        case nil:
            update { $0.status = .failed }
        }
    }

    func settle(on free: [Int]) {
        if free.contains(state.digits) {
            update { $0.status = .available }
        } else if !digitsTyped, let other = settings.generator.digits(from: free) {
            update {
                $0.digits = other
                $0.status = .available
            }
        } else {
            update { $0.status = .taken }
        }
    }

    /// Only with the name and number the person saw when they tapped: the check can move the number to a free one.
    func create(name: String, digits: Int) async {
        switch state.status {
        case .available where state.name == name && state.digits == digits:
            break
        case .failed:
            update { $0.creation = .checkFailed }
            return
        default:
            update { $0.creation = .idle }
            return
        }
        let username = Username(name: name, digits: digits)
        do {
            switch try await interactor.createAccount(for: username) {
            case .created:
                wireframe.finishWithNewAccount()
            case .existing:
                wireframe.continueWithExistingAccount(prefilling: username)
            }
        } catch {
            logger.error("Minimal onboarding could not create the account: \(error)")
            update { $0.creation = .failed(message: String(localized: .claimUsernameActionError)) }
        }
    }

    static func leavesNoNumber(_ answer: MinimalOnboardingNameCheck) -> Bool {
        switch answer {
        case let .available(free):
            free.isEmpty
        case .taken,
             .invalid:
            true
        }
    }
}
