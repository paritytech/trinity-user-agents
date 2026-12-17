import Foundation
import TrUAPIHost

/// The Trinity stack this build runs.
///
/// The app target's "Bundle Trinity stacks" build phase copies the build config
/// that `TRINITY_STACK_BUILD_CONFIG` names as `stack.build.json`, and the
/// descriptor copy the config names as `stack.json`. The core reads the stack's
/// link and the build's policy on reserved values from the config, and checks
/// the descriptor against the link's key if the link carries one.
enum TrUAPIBundledStack {
    enum Error: Swift.Error, Equatable {
        case missingResource(name: String)
        case notOpened
    }

    /// The stack this build runs, opened on first use, which may come before the
    /// runtime starts, so links and trust are judged by the core's stack. `nil`
    /// when the bundled copy is missing or refused; the error is logged here and
    /// the runtime reports it again when it starts.
    static let opened: Stack? = {
        do {
            return try Stack.openBundled(stack: load())
        } catch {
            Logger.shared.error("The bundled Trinity stack could not be opened: \(error)")
            return nil
        }
    }()

    /// The stack read from `bundle`, as the core takes it.
    static func load(from bundle: Bundle = .main) throws -> BundledStack {
        try BundledStack(
            config: contents(of: "stack.build", in: bundle),
            descriptor: contents(of: "stack", in: bundle)
        )
    }
}

private extension TrUAPIBundledStack {
    static func contents(of resource: String, in bundle: Bundle) throws -> Data {
        guard let url = bundle.url(forResource: resource, withExtension: "json") else {
            throw Error.missingResource(name: "\(resource).json")
        }
        return try Data(contentsOf: url)
    }
}

extension Stack? {
    /// The stack, or `TrUAPIBundledStack.Error.notOpened` when there is none.
    func orNotOpened() throws -> Stack {
        guard let self else { throw TrUAPIBundledStack.Error.notOpened }

        return self
    }
}
