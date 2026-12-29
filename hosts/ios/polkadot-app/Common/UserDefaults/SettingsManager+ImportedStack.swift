import Foundation
import Keystore_iOS
import TrUAPIHost

/// The stack the person picked, and whether this process runs it.
enum StackPick: Equatable {
    case bundled
    case running(name: String)
    /// The app runs its own stack instead.
    case notOpened(name: String)

    /// The name every screen shows. `nil` while the app runs its own stack.
    var runningName: String? {
        guard case let .running(name) = self else { return nil }
        return name
    }
}

/// The stack the app runs from its next launch. Every stack shares the pick, so it goes through
/// `SettingsManager.shared`.
extension SettingsManagerProtocol {
    // The link is what picks a stack, so it is never there with another stack's name.
    func pickImportedStack(link: String, name: String) {
        pickBundledStack()
        set(string: name, for: .importedStackName)
        set(string: link, for: .importedStackLink)
    }

    func pickBundledStack() {
        removeValue(for: .importedStackLink)
        removeValue(for: .importedStackName)
    }

    func stackPick(running: BundledStack) throws -> StackPick {
        guard
            let link = string(for: .importedStackLink),
            let name = string(for: .importedStackName)
        else {
            return .bundled
        }

        guard let picked = try? running.importing(link).storage() else { return .notOpened(name: name) }
        // An update can make the picked stack the build's own.
        guard picked != .bundled else { return .bundled }

        return try picked == running.storage() ? .running(name: name) : .notOpened(name: name)
    }
}
