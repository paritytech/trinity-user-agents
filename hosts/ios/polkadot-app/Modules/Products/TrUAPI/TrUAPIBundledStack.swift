import Foundation
import TrUAPIHost

/// The Trinity stack this build runs.
///
/// The app target's "Bundle Trinity stacks" build phase copies the build config
/// that `TRINITY_STACK_BUILD_CONFIG` names as `stack.build.json`, and the
/// descriptor copy the config names as `stack.json`. The core reads the stack's
/// link and the build's policy on reserved values from the config, and checks
/// the descriptor against the link's key if the link carries one. A stack with a
/// file in `chain-facts/` beside its copy ships that as `stack.chain-facts.json`.
enum TrUAPIBundledStack {
    enum Error: Swift.Error, Equatable {
        case missingResource(name: String)
        case unreadableResource(name: String)
        case notOpened
    }

    /// The stack in the app's own bundle, read on first use, or why it cannot be read.
    static let loaded = Result { try load() }

    /// The stack this build runs, opened on first use, which may come before the
    /// runtime starts, so links and trust are judged by the core's stack. `nil`
    /// when the bundled copy is missing, unreadable or refused. The copy and the
    /// checks on it are the same on every launch, so only a broken build gets `nil`.
    static let opened: Stack? = {
        do {
            return try Stack.openBundled(stack: loaded.get())
        } catch {
            Logger.shared.error("[truapi.stack] The bundled Trinity stack could not be opened: \(error)")
            return nil
        }
    }()

    /// The stack this build runs. The app cannot run without it, so a build whose stack
    /// does not open stops at the first read.
    static let stack: Stack = {
        guard let opened else {
            preconditionFailure("The bundled Trinity stack did not open")
        }
        return opened
    }()

    /// The chain id this build uses for `role`, such as `release-people` for `.people`. The app cannot run without
    /// it, so a build whose stack does not load stops at the first read.
    static func chainId(role: ChainIdentifier) -> String {
        do {
            return try loaded.get().chainId(role: role)
        } catch {
            preconditionFailure("The bundled Trinity stack did not load, so the app has no \(role) chain id: \(error)")
        }
    }

    /// The stack read from `bundle`, as the core takes it. A resource that cannot be read fails
    /// with its name only, since the open failure leaves the device and Foundation's errors
    /// carry the file's path.
    static func load(from bundle: Bundle = .main) throws -> BundledStack {
        try BundledStack(
            config: contents(of: "stack.build", in: bundle),
            descriptor: contents(of: "stack", in: bundle)
        )
    }

    /// What the stack's chains said of themselves when its copy was written. `StackServices.chainFacts` takes the
    /// address prefixes from it, and the tokens until the core has read the chains. `nil` when `bundle` ships none.
    static func chainFacts(from bundle: Bundle = .main) throws -> Data? {
        let resource = "stack.chain-facts"
        guard bundle.url(forResource: resource, withExtension: "json") != nil else { return nil }
        return try contents(of: resource, in: bundle)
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
