import DesignSystem
import SwiftUI
import UIKit

/// What the Minimal screen shows: a name and a theme asked for together, the theme picked on the theme line.
///
/// A typed name and number are cleaned here as they are typed, so the field shows at once what the presenter is told.
@MainActor
@Observable
public final class MinimalOnboardingViewModel {
    public struct State: Equatable, Sendable {
        public var name: String
        public var digits: Int
        public var isGenerated: Bool
        public var status: NameStatus
        public var creation: Creation
        public var canContinue: Bool
        public var canRecover: Bool
        /// Counts names landing from the dice, so the screen lets each one settle into place.
        public var landings: Int

        public init(
            name: String,
            digits: Int,
            isGenerated: Bool = true,
            status: NameStatus = .idle,
            creation: Creation = .idle,
            canContinue: Bool = false,
            canRecover: Bool = true,
            landings: Int = 0
        ) {
            self.name = name
            self.digits = digits
            self.isGenerated = isGenerated
            self.status = status
            self.creation = creation
            self.canContinue = canContinue
            self.canRecover = canRecover
            self.landings = landings
        }
    }

    /// What the network said about the name shown.
    public enum NameStatus: Equatable, Sendable {
        case idle
        case tooShort(minimum: Int)
        case checking
        case available
        case taken
        case invalid
        case failed
    }

    public enum Creation: Equatable, Sendable {
        case idle
        case running
        case checkFailed
        case failed(message: String)
    }

    struct Hint: Equatable {
        enum Tone {
            case quiet
            case waiting
            case good
            case bad
        }

        let text: String
        let tone: Tone
    }

    public var onNameChange: (String) -> Void = { _ in }
    public var onDigitsChange: (Int) -> Void = { _ in }
    public var onReroll: () -> Void = {}
    public var onThemeChange: (ThemeSelection) -> Void = { _ in }
    public var onContinue: () -> Void = {}
    public var onRecover: () -> Void = {}

    let line: DSThemeLineModel
    private(set) var name = ""
    private(set) var digits = 1
    private(set) var landings = 0
    private(set) var rerollCount = 0
    private(set) var hint: Hint?
    private(set) var canContinue = false
    private(set) var isCreating = false
    private(set) var canRecover = false

    var paper: UIColor { ThemesRegistry.makeTheme(line.theme).colors.bgSurfaceMain }
    var ink: UIColor { ThemesRegistry.makeTheme(line.theme).colors.bgSurfaceContainerInverted }

    @ObservationIgnored private let haptic = UIImpactFeedbackGenerator(style: .light)

    public init(initialTheme: ThemeSelection) {
        line = DSThemeLineModel(initialTheme: initialTheme)
        line.onSettle = { [weak self] in self?.onThemeChange($0) }
    }

    /// Changes only what differs, so the name and the number redraw only when they change.
    public func apply(_ state: State) {
        if name != state.name {
            name = state.name
        }
        if digits != state.digits {
            digits = state.digits
        }
        if canRecover != state.canRecover {
            canRecover = state.canRecover
        }
        if canContinue != state.canContinue {
            canContinue = state.canContinue
        }
        if isCreating != (state.creation == .running) {
            isCreating = state.creation == .running
        }
        let hint = Self.hint(for: state)
        if self.hint != hint {
            self.hint = hint
        }
        if landings != state.landings {
            landings = state.landings
            haptic.impactOccurred(intensity: 0.6)
        }
    }

    func setName(_ text: String) {
        name = Self.cleanName(text)
        onNameChange(name)
    }

    func setDigits(_ value: Int) {
        digits = Self.cleanDigits(value)
        onDigitsChange(digits)
    }

    func reroll() {
        rerollCount += 1
        onReroll()
    }

    func finish() {
        onContinue()
    }

    func recover() {
        onRecover()
    }
}

extension MinimalOnboardingViewModel {
    /// Lower-case Latin letters only, as a username takes them: its number goes after the dot.
    static func cleanName(_ text: String) -> String {
        String(text.lowercased().filter { $0.isASCII && $0.isLetter }.prefix(UsernameSuggestions.maxLength))
    }

    /// A number after the dot runs from 01 to 99.
    static func cleanDigits(_ value: Int) -> Int {
        min(99, max(1, value))
    }

    static func hint(for state: State) -> Hint? {
        switch state.creation {
        case .running:
            Hint(text: String(localized: .minimalOnboardingCreating), tone: .waiting)
        case .checkFailed:
            Hint(text: String(localized: .minimalOnboardingContinueCheckFailed), tone: .bad)
        case let .failed(message):
            Hint(text: message, tone: .bad)
        case .idle:
            nameHint(status: state.status, isGenerated: state.isGenerated)
        }
    }

    /// A generated name was checked before it was offered, so only a typed one shows how its check goes.
    private static func nameHint(status: NameStatus, isGenerated: Bool) -> Hint? {
        switch status {
        case .idle:
            nil
        case let .tooShort(minimum):
            Hint(text: String(localized: .minimalOnboardingNameTooShort(count: minimum)), tone: .quiet)
        case .checking:
            isGenerated ? nil : Hint(text: String(localized: .minimalOnboardingNameChecking), tone: .waiting)
        case .available:
            isGenerated ? nil : Hint(text: String(localized: .claimUsernameIsAvailable), tone: .good)
        case .taken:
            Hint(text: String(localized: .claimUsernameIsTaken), tone: .bad)
        case .invalid:
            Hint(text: String(localized: .claimUsernameIsInvalid), tone: .bad)
        case .failed:
            isGenerated ? nil : Hint(text: String(localized: .minimalOnboardingNameCheckFailed), tone: .quiet)
        }
    }
}
