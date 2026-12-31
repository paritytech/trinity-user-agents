import Foundation
import Keystore_iOS
import TrUAPIHost

/// The Trinity stack the app runs: this build's own, unless the person picked an imported one.
///
/// The app target's "Bundle Trinity stacks" build phase copies the build config
/// that `TRINITY_STACK_BUILD_CONFIG` names as `stack.build.json`, and the
/// descriptor copy the config names as `stack.json`. The core reads the stack's
/// link and the build's policy on reserved values from the config, and checks
/// the descriptor against the link's key if the link carries one. The phase also
/// copies the stack's file in `chain-facts/` as `stack.chain-facts.json`.
enum TrUAPIBundledStack {
    enum Error: Swift.Error, Equatable {
        case missingResource(name: String)
        case unreadableResource(name: String)
        case notOpened
    }

    /// The stack this process runs, picked on first use and fixed until the next launch, or why the app's own bundle
    /// cannot be read.
    static let loaded = Result {
        #if TESTNET_FEATURE
            return try stackToRun(importedFrom: SettingsManager.shared.string(for: .importedStackLink), in: load())
        #else
            // A Nightly build installed before this one may have left a picked stack.
            return try load()
        #endif
    }

    /// The stack the person picked, against the one this process runs. `.bundled` when the app's own bundle
    /// cannot be read.
    static var pick: StackPick {
        (try? SettingsManager.shared.stackPick(running: loaded.get())) ?? .bundled
    }

    /// The chain facts in the app's own bundle, read on first use, or why they cannot be read.
    static let loadedChainFacts = Result { try chainFacts() }

    /// The stack this process runs, opened on first use, which may come before the
    /// runtime starts, so links and trust are judged by the core's stack. `nil`
    /// when the copy is missing, unreadable or refused. The bundled copy and the
    /// checks on it are the same on every launch, so there only a broken build gets
    /// `nil`. An imported stack was already opened once by ``loaded``.
    static let opened: Stack? = {
        do {
            let running = try loaded.get()
            // Only an imported stack needs the directory, and ``loaded`` has already opened it there.
            let directory = try? TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: running.storage())
            return try Stack.openBundled(stack: running, databaseDirectory: directory)
        } catch {
            // A tagged line leaves the device, and an imported stack's error can name its servers.
            let tag = (try? loaded.get().imported) == nil ? "[truapi.stack] " : ""
            Logger.shared.error("\(tag)The Trinity stack could not be opened: \(error)")
            return nil
        }
    }()

    /// The stack this process runs. The app cannot run without it, so a build whose stack
    /// does not open stops at the first read.
    static let stack: Stack = {
        guard let opened else {
            preconditionFailure("The Trinity stack did not open")
        }
        return opened
    }()

    /// The stack read from `bundle`, as the core takes it. A resource that cannot be read fails
    /// with its name only, since the open failure leaves the device and Foundation's errors
    /// carry the file's path.
    static func load(from bundle: Bundle = .main) throws -> BundledStack {
        try BundledStack(
            config: contents(of: "stack.build", in: bundle),
            descriptor: contents(of: "stack", in: bundle)
        )
    }

    /// The stack imported from `link`, in the build that ships `bundled`.
    ///
    /// Gives `bundled` when there is no link or the app cannot start on the imported stack, for instance after an
    /// update that needs a service its stored copy lacks. The person's pick stays, so the next launch tries it again.
    static func stackToRun(
        importedFrom link: String?,
        in bundled: BundledStack,
        launchServices: (BundledStack, String) throws -> StackServices = {
            try $0.launchServices(databaseDirectory: $1)
        },
        logger: LoggerProtocol = Logger.shared
    ) -> BundledStack {
        guard let link else { return bundled }

        let imported = bundled.importing(link)
        do {
            let directory = try TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: imported.storage())
            // Fails for a service the app needs and cannot read, before anything starts on this stack.
            _ = try LaunchedServices(launchServices(imported, directory))
            return imported
        } catch {
            // No `[truapi.stack]` tag: a tagged line leaves the device, and the error can name the stack's servers.
            logger.error("Running the bundled stack, since the imported one did not open: \(error)")
            return bundled
        }
    }

    /// What the stack's chains said of themselves when its copy was written. `StackServices.chainFacts` takes the
    /// address prefixes from it, and the tokens until the core has read the chains.
    static func chainFacts(from bundle: Bundle = .main) throws -> Data {
        try contents(of: "stack.chain-facts", in: bundle)
    }
}

private extension TrUAPIBundledStack {
    static func contents(of resource: String, in bundle: Bundle) throws -> Data {
        guard let url = bundle.url(forResource: resource, withExtension: "json") else {
            throw Error.missingResource(name: "\(resource).json")
        }
        guard let data = try? Data(contentsOf: url) else {
            throw Error.unreadableResource(name: "\(resource).json")
        }
        return data
    }
}

extension Stack? {
    /// The stack, or `TrUAPIBundledStack.Error.notOpened` when there is none.
    func orNotOpened() throws -> Stack {
        guard let self else { throw TrUAPIBundledStack.Error.notOpened }

        return self
    }
}
