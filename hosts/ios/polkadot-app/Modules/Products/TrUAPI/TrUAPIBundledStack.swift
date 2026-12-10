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
        case unreadableResource(name: String)
    }

    /// The stack this build runs, opened on first use, which may come before the
    /// runtime starts, so links and trust are judged by the core's stack. `nil`
    /// when the bundled copy is missing, unreadable or refused. The error is logged only
    /// here: the app takes its TLD from this stack, so it stops at the root
    /// screen, with no retry because this value is kept for the process, and
    /// never starts the runtime.
    static let opened: Stack? = {
        do {
            return try Stack.openBundled(stack: load())
        } catch {
            Logger.shared.error("[truapi.stack] The bundled Trinity stack could not be opened: \(error)")
            return nil
        }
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
