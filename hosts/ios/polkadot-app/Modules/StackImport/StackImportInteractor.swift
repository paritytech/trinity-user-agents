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
    private let logger: LoggerProtocol
    private let state = OSAllocatedUnfairLock(initialState: State())

    init(
        running: Result<BundledStack, Error>,
        importer: StackImporting,
        settings: SettingsManagerProtocol,
        logger: LoggerProtocol
    ) {
        self.running = running
        self.importer = importer
        self.settings = settings
        self.logger = logger
    }
}

extension StackImportInteractor: StackImportInteractorInputProtocol {
    func importStack(link: String) {
        cancel()
        state.withLock { state in
            state.importing = Task { [weak self, previous = state.importing] in
                // The core cannot stop an import, and a cancelled one deletes what it stored once the core returns.
                await previous?.value
                await self?.offerStack(at: link)
            }
        }
    }

    func cancel() {
        let offered = state.withLock { state in
            state.importing?.cancel()
            defer { state.offered = nil }
            return state.offered
        }
        remove(offered?.createdDirectory)
    }

    func confirm() -> Bool {
        guard let offered = state.withLock({ $0.offered }) else { return false }

        if let name = offered.name {
            settings.pickImportedStack(link: offered.link, name: name)
        } else {
            settings.pickBundledStack()
        }
        return true
    }
}

private extension StackImportInteractor {
    struct Offer {
        let link: String
        /// `nil` for the bundled stack.
        let name: String?
        /// The stack's directory when this import created it, so it holds nothing of the person's.
        let createdDirectory: URL?
    }

    struct State {
        var importing: Task<Void, Never>?
        var offered: Offer?
    }

    func offerStack(at link: String) async {
        guard !Task.isCancelled else { return }

        do {
            let running = try running.get()
            let storage = try running.importing(link).storage()
            if try storage == running.storage() {
                try await report {
                    // A picked stack that did not open would be tried again at the next launch.
                    if storage == .bundled { settings.pickBundledStack() }
                    presenter?.didFindRunningStack()
                }
            } else {
                try await importStack(from: link, in: running, into: storage)
            }
        } catch {
            try? await report {
                // No `[truapi.stack]` tag: a tagged line leaves the device, and the error can name the stack's servers.
                logger.error("The stack import failed: \(error)")
                presenter?.didFail(with: error)
            }
        }
    }

    func importStack(from link: String, in build: BundledStack, into storage: StackStorage) async throws {
        let directory = storage.applicationSupportDirectory
        let isNew = storage != .bundled && !FileManager.default.fileExists(atPath: directory.path)
        let createdDirectory = isNew ? directory : nil
        do {
            let imported = try await importer.importStack(
                build.importing(link),
                databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: storage)
            )
            let offer = Offer(link: link, name: imported.pickedName, createdDirectory: createdDirectory)
            try await report {
                state.withLock { $0.offered = offer }
                presenter?.didOffer(imported)
            }
        } catch {
            remove(createdDirectory)
            throw error
        }
    }

    /// On the main actor, where the person cancels, so a cancelled import reports nothing.
    @MainActor
    func report(_ outcome: @MainActor () -> Void) throws {
        try Task.checkCancellation()
        outcome()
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

private extension StackImport {
    var pickedName: String? {
        switch self {
        case .bundled: nil
        case let .imported(prompt): prompt.displayName
        }
    }
}
