import Foundation
import Keystore_iOS
import os
import TrUAPIHost

/// Imports the stack a link names and picks it for the next launch once the person confirms.
final class StackImportInteractor {
    weak var presenter: StackImportInteractorOutputProtocol?

    private let running: Result<BundledStack, Error>
    private let importer: StackImporting
    private let settings: SettingsManagerProtocol
    private let reminders: StackReminderCanceller
    private let logger: LoggerProtocol
    private let state = OSAllocatedUnfairLock(initialState: State.idle)

    init(
        running: Result<BundledStack, Error>,
        importer: StackImporting,
        settings: SettingsManagerProtocol,
        reminders: StackReminderCanceller,
        logger: LoggerProtocol
    ) {
        self.running = running
        self.importer = importer
        self.settings = settings
        self.reminders = reminders
        self.logger = logger
    }
}

extension StackImportInteractor: StackImportInteractorInputProtocol {
    func importStack(link: String) {
        cancel()
        state.withLock { state in
            state = .importing(link: link, Task { [weak self] in await self?.offerStack(at: link) })
        }
    }

    func cancel() {
        endImport()
    }

    func decline() {
        if let link = endImport() { dropUnopenedPick(of: link) }
    }

    func confirm() throws -> Bool {
        guard case let .offered(offer) = state.withLock({ $0 }) else { return false }

        let old = try running.get().storage()
        let new: StackStorage
        switch offer {
        case .bundled:
            settings.pickBundledStack()
            new = .bundled
        case let .imported(link, name, storage, staging):
            if let staging { try move(staging, to: storage.applicationSupportDirectory) }
            settings.pickImportedStack(link: link, name: name)
            new = storage
        }
        reminders.cancelReminders(of: old, switchingTo: new)
        state.withLock { $0 = .idle }
        return true
    }
}

private extension StackImportInteractor {
    enum Offer {
        case bundled
        /// A stack that is new to this app waits in `staging` for the person's answer. `staging` is `nil` for a stack
        /// that already has its own directory, which may hold the person's data.
        case imported(link: String, name: String, storage: StackStorage, staging: URL?)
    }

    enum State {
        case idle
        case importing(link: String, Task<Void, Never>)
        case offered(Offer)
    }

    /// Stops the import or drops its offer, and gives the link of the imported stack.
    @discardableResult
    func endImport() -> String? {
        let ended = state.withLock { state in
            defer { state = .idle }
            return state
        }
        switch ended {
        case .idle, .offered(.bundled):
            return nil
        case let .importing(link, task):
            task.cancel()
            return link
        case let .offered(.imported(link, _, _, staging)):
            remove(staging)
            return link
        }
    }

    func offerStack(at link: String) async {
        guard !Task.isCancelled else { return }

        do {
            let running = try running.get()
            let storage = try running.importing(link).storage()
            if try running.isAt(link: link) {
                try await report(.idle) {
                    // A picked stack that did not open would be tried again at the next launch.
                    if storage == .bundled { settings.pickBundledStack() }
                    presenter?.didFindRunningStack()
                }
            } else {
                try await importStack(from: link, in: running, into: storage)
            }
        } catch {
            try? await report(.idle) {
                // No `[truapi.stack]` tag: a tagged line leaves the device, and the error can name the stack's servers.
                logger.error("The stack import failed: \(error)")
                presenter?.didFail(with: error)
            }
        }
    }

    func importStack(from link: String, in build: BundledStack, into storage: StackStorage) async throws {
        let directory = storage.applicationSupportDirectory
        // The core goes on with a cancelled import, so each import of a new stack gets its own directory. If the app is
        // killed first, iOS clears it.
        let staging = FileManager.default.fileExists(atPath: directory.path)
            ? nil
            : FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        do {
            let imported = try await importer.importStack(
                build.importing(link),
                databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory(in: staging ?? directory)
            )
            let offer: Offer = switch imported {
            case .bundled: .bundled
            case let .imported(prompt):
                .imported(link: link, name: prompt.displayName, storage: storage, staging: staging)
            }
            // A signed stack keeps its storage when its publisher moves it.
            let isNewAddress = try storage == build.storage()
            try await report(.offered(offer)) { presenter?.didOffer(imported, isNewAddress: isNewAddress) }
        } catch {
            remove(staging)
            throw error
        }
    }

    /// On the main actor, where the person cancels, so a cancelled import reports nothing.
    @MainActor
    func report(_ next: State, _ outcome: @MainActor () -> Void) throws {
        try Task.checkCancellation()
        state.withLock { $0 = next }
        outcome()
    }

    /// A picked stack that did not open is tried again at the next launch, from a copy the import may have renewed.
    func dropUnopenedPick(of link: String) {
        guard
            let running = try? running.get(),
            case .notOpened = try? settings.stackPick(running: running),
            let pickedLink = settings.string(for: .importedStackLink),
            let picked = try? running.importing(pickedLink).storage(),
            picked == (try? running.importing(link).storage())
        else {
            return
        }
        settings.pickBundledStack()
    }

    func move(_ staging: URL, to directory: URL) throws {
        do {
            try FileManager.default.createDirectory(
                at: directory.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            try FileManager.default.moveItem(at: staging, to: directory)
        } catch {
            logger.error("Failed to keep a confirmed stack: \(error)")
            throw error
        }
    }

    func remove(_ directory: URL?) {
        guard let directory else { return }

        do {
            try FileManager.default.removeItem(at: directory)
        } catch {
            logger.error("Failed to delete a declined stack: \(error)")
        }
    }
}
