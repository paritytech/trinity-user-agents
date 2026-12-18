import Foundation
import IssueMonitoring
import TrUAPIHost

/// The service URLs the app opens.
struct StackServiceUrls: Equatable {
    let dub: URL
    let turn: URL
    let ipfsGateway: URL
}

extension StackServiceUrls {
    /// Fails when Foundation cannot read one of the URLs `services` names.
    init(_ services: StackServices) throws {
        guard
            let dub = URL(string: services.dub),
            let turn = URL(string: services.turn),
            let ipfsGateway = URL(string: services.ipfsGateway)
        else {
            throw StackServicesUnavailable()
        }
        self.init(dub: dub, turn: turn, ipfsGateway: ipfsGateway)
    }
}

/// The stack's services could not be read, or lack one the app needs.
struct StackServicesUnavailable: Error {}

protocol StackServicesStoreProtocol: AnyObject, Sendable {
    /// The services of the stack the core starts from, or `nil` when the app cannot read them.
    func services() -> StackServices?
}

/// Reads `BundledStack.launchServices(databaseDirectory:)` once per launch and keeps the result, since features such as
/// Coinage capture it when they start.
final class StackServicesStore: StackServicesStoreProtocol, @unchecked Sendable {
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
    private lazy var launched: LaunchedServices? = readOnce()

    init(read: @escaping () throws -> StackServices, logger: LoggerProtocol, issues: IssueReporting) {
        self.read = read
        self.logger = logger
        self.issues = issues
    }

    func services() -> StackServices? {
        lock.withLock { launched?.services }
    }

    /// The URLs of ``services()``, `nil` exactly when it is.
    func urls() -> StackServiceUrls? {
        lock.withLock { launched?.urls }
    }
}

private struct LaunchedServices {
    let services: StackServices
    let urls: StackServiceUrls
}

private extension StackServicesStore {
    func readOnce() -> LaunchedServices? {
        do {
            let services = try read()
            return try LaunchedServices(services: services, urls: StackServiceUrls(services))
        } catch {
            logger.error("[truapi] the app cannot read its services from the stack: \(error)")
            issues.report(CriticalIssue(flow: "trinity-stack", kind: "services-unreadable", error: error))
            return nil
        }
    }
}
