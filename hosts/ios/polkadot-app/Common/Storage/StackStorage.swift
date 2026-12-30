import Foundation

/// Where one Trinity stack keeps its data on this device. Every store whose data belongs to a stack asks it for its
/// directory or key, so two stacks never read or overwrite each other's data.
///
/// `name` is what the core's `BundledStack.storageName()` gives. The bundled stack has none and uses the plain paths
/// and keys. Any other stack's data goes under its name. The stack's chains cannot take the name's place, because a
/// fork has the same genesis hashes as its source.
struct StackStorage: Hashable {
    static let bundled = StackStorage(name: nil)

    let name: String?

    func directory(in container: URL) -> URL {
        guard let name else { return container }

        return Self.stacksDirectory(in: container).appendingPathComponent(name, isDirectory: true)
    }

    func key(_ key: String) -> String {
        guard let name else { return key }

        return "\(name).\(key)"
    }

    /// `key` without the name ``key(_:)`` put before it.
    static func unscoped(_ key: String) -> String {
        String(key.trimmingPrefix(#/stack-[0-9a-f]{32}\./#))
    }

    /// Holds one directory per named stack, in each container that has per-stack files.
    static func stacksDirectory(in container: URL) -> URL {
        container.appendingPathComponent("Stacks", isDirectory: true)
    }
}

extension StackStorage {
    static let coreDataDirectoryName = "CoreData"

    var applicationSupportDirectory: URL {
        directory(in: .applicationSupportDirectory)
    }

    /// Both Core Data stores and the chat message counter, which the app shares with the notification extension.
    var coreDataDirectory: URL {
        directory(in: SharedContainerGroup.containerURL).appendingPathComponent(Self.coreDataDirectoryName)
    }
}

// MARK: - The stack the app runs, for the notification extension and the next launch

extension StackStorage {
    /// The stack the app was running when it last launched.
    static func running(in defaults: UserDefaults = SharedContainerGroup.userDefaults) -> StackStorage {
        StackStorage(name: defaults.string(forKey: SettingsKey.runningStack.rawValue))
    }

    /// The app calls it at launch, before it opens a store. A stack picked for the next launch does not belong here:
    /// the extension would write to it while the app still runs this one.
    func publishAsRunning(in defaults: UserDefaults = SharedContainerGroup.userDefaults) {
        defaults.set(name, forKey: SettingsKey.runningStack.rawValue)
        defaults.synchronize()
    }
}
