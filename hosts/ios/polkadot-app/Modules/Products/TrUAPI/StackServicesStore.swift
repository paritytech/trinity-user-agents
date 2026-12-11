import Foundation
import IssueMonitoring
import TrUAPIHost

extension StackServices {
    // The core parses every service URL when it verifies a descriptor.
    var dubUrl: URL { URL(string: dub)! }
    var turnUrl: URL { URL(string: turn)! }
    var ipfsGatewayUrl: URL { URL(string: ipfsGateway)! }
}

/// The stack's services could not be read, or lack one the app needs.
struct StackServicesUnavailable: Error {}

protocol StackServicesProviding: AnyObject, Sendable {
    /// The services of the stack the core starts from, or `nil` when the app cannot read them.
    func services() -> StackServices?
}

/// Reads the services `BundledStack.launchServices(databaseDirectory:)` gives once per launch and keeps them for the
/// run, since features such as Coinage capture them when they start.
final class StackServicesStore: StackServicesProviding, @unchecked Sendable {
    static let shared = StackServicesStore(
        read: {
            try TrUAPIBundledStack.load()
                .launchServices(databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory())
        },
        logger: Logger.shared,
        issues: IssueReportingFacade.shared
    )

    private let read: () throws -> StackServices
    private let logger: LoggerProtocol
    private let issues: IssueReporting
    private let lock = NSLock()
    private lazy var launched: StackServices? = readOnce()

    init(read: @escaping () throws -> StackServices, logger: LoggerProtocol, issues: IssueReporting) {
        self.read = read
        self.logger = logger
        self.issues = issues
    }

    func services() -> StackServices? {
        lock.withLock { launched }
    }
}

private extension StackServicesStore {
    func readOnce() -> StackServices? {
        do {
            return try read()
        } catch {
            logger.error("[truapi] the app cannot read its services from the stack: \(error)")
            issues.report(CriticalIssue(flow: "trinity-stack", kind: "services-unreadable", error: error))
            return nil
        }
    }
}
