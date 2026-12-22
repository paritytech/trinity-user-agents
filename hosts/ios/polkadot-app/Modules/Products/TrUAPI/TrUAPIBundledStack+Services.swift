import Foundation
import IssueMonitoring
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

/// Which URL of the stack's services Foundation cannot read.
enum StackServicesError: Error {
    case unreadableDubUrl
    case unreadableTurnUrl
    case unreadableIpfsGatewayUrl
}

extension StackServicesError: ReportableError {
    var reportCode: String { "\(self)" }
}

struct LaunchedServices {
    let services: StackServices
    let urls: StackServiceUrls
}

extension TrUAPIBundledStack {
    /// The services of the stack the core starts from, read on first use and kept for the run, since features such as
    /// Coinage capture them when they start. `nil` when the app cannot read them.
    static let openedServices: LaunchedServices? = readServices(
        {
            let directory: String?
            do {
                directory = try TrUAPIHostRuntimeProvider.coreDatabaseDirectory()
            } catch {
                Logger.shared.warning("[truapi] taking the services from the bundled stack: \(error)")
                directory = nil
            }
            return try load().launchServices(databaseDirectory: directory)
        },
        logger: Logger.shared,
        issues: IssueReportingFacade.shared
    )

    /// ``openedServices`` for code that runs after the launch checked them: `RootGate.StackServices` stops the launch
    /// when they are `nil`, and `truapi-host stack verify --config` refuses a build whose stack lacks one.
    static let services: LaunchedServices = {
        guard let openedServices else {
            preconditionFailure("the launch stops before this when the stack's services are unreadable")
        }
        return openedServices
    }()

    static func readServices(
        _ read: () throws -> StackServices,
        logger: LoggerProtocol,
        issues: IssueReporting
    ) -> LaunchedServices? {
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
