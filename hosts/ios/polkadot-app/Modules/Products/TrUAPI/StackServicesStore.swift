import Foundation
import IssueMonitoring
import os
import TrUAPIHost

/// The service URLs the app opens.
struct StackServiceUrls {
    let dub: URL
    let turn: URL
    let ipfsGateway: URL
}

extension StackServiceUrls {
    /// Throws for the first URL in `services` that Foundation cannot read.
    init(_ services: StackServices) throws {
        guard let dub = URL(string: services.dub) else {
            throw StackServicesError.unreadableDubUrl
        }
        guard let turn = URL(string: services.turn) else {
            throw StackServicesError.unreadableTurnUrl
        }
        guard let ipfsGateway = URL(string: services.ipfsGateway) else {
            throw StackServicesError.unreadableIpfsGatewayUrl
        }
        self.init(dub: dub, turn: turn, ipfsGateway: ipfsGateway)
    }
}

/// Why the app has no services from the stack: the launch could not read them (`unavailable`), or Foundation cannot
/// read one of their URLs.
enum StackServicesError: Error {
    case unavailable
    case unreadableDubUrl
    case unreadableTurnUrl
    case unreadableIpfsGatewayUrl
}

extension StackServicesError: ReportableError {
    var reportCode: String { "\(self)" }
}

protocol StackServicesStoreProtocol: AnyObject, Sendable {
    /// The services of the stack the core starts from, or `nil` when the app cannot read them.
    func services() -> StackServices?
}

/// Reads `BundledStack.launchServices(databaseDirectory:)` once per launch and keeps the result, since features such as
/// Coinage capture it when they start.
final class StackServicesStore: StackServicesStoreProtocol, @unchecked Sendable {
    static let shared = StackServicesStore(
        read: {
            let directory: String?
            do {
                directory = try TrUAPIHostRuntimeProvider.coreDatabaseDirectory()
            } catch {
                Logger.shared.warning("[truapi] taking the services from the bundled stack: \(error)")
                directory = nil
            }
            return try TrUAPIBundledStack.load().launchServices(databaseDirectory: directory)
        },
        logger: Logger.shared,
        issues: IssueReportingFacade.shared
    )

    private let read: () throws -> StackServices
    private let logger: LoggerProtocol
    private let issues: IssueReporting
    private let lock = OSAllocatedUnfairLock()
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

    /// ``services()`` and ``urls()`` for code that runs after the launch checked them: `MissingLaunchInput` stops the
    /// launch when they are `nil`, and `truapi-host stack verify --config` refuses a build whose stack lacks one.
    func launchedServices() -> LaunchedServices {
        guard let launched = lock.withLock({ self.launched }) else {
            preconditionFailure("the launch stops before this when the stack's services are unreadable")
        }
        return launched
    }
}

struct LaunchedServices {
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
