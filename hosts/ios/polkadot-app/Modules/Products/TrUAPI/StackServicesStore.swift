import Coinage
import Foundation
import Revive
import SubstrateSdk
import TrUAPIHost

/// The services and contracts of the stack the core starts from that the app's own features call.
struct AppStackServices: Equatable {
    let dubUrl: URL
    let turnUrl: URL
    let ipfsGatewayUrl: URL
    let dotNsContentResolver: EvmAddress
    /// `nil` when the stack names no registry, which leaves names on the content resolver.
    let dotNsRegistry: EvmAddress?
    let accountDataStore: EvmAddress?
    let coinageInstanceId: CoinageInstanceId
}

extension AppStackServices {
    /// `nil` when a service is not a URL.
    init?(_ services: StackServices) {
        guard
            let dubUrl = URL(string: services.dub),
            let turnUrl = URL(string: services.turn),
            let ipfsGatewayUrl = URL(string: services.ipfsGateway)
        else {
            return nil
        }

        self.init(
            dubUrl: dubUrl,
            turnUrl: turnUrl,
            ipfsGatewayUrl: ipfsGatewayUrl,
            dotNsContentResolver: services.dotnsContentResolver,
            dotNsRegistry: services.dotnsRegistry,
            accountDataStore: services.accountDataStore,
            coinageInstanceId: services.coinageInstance
        )
    }
}

/// The stack's services could not be read, or lack one the app needs.
struct StackServicesUnavailable: Error {}

protocol StackServicesProviding: AnyObject, Sendable {
    /// The services of the stack the core starts from, or `nil` when the app cannot read them.
    func services() -> AppStackServices?
}

/// Reads, once per launch, the services of the stack the core will start from, as
/// `BundledStack.launchServices(databaseDirectory:)` gives them. The app keeps them for the run, as features such as
/// Coinage capture them when they start. A newer copy that names others runs from the next start, and the core's
/// stack status asks the user to restart.
final class StackServicesStore: StackServicesProviding, @unchecked Sendable {
    static let shared = StackServicesStore(
        read: {
            try TrUAPIBundledStack.load()
                .launchServices(databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory())
        },
        logger: Logger.shared
    )

    private let read: () throws -> StackServices
    private let logger: LoggerProtocol
    private let lock = NSLock()
    private var launched: Launched?

    init(read: @escaping () throws -> StackServices, logger: LoggerProtocol) {
        self.read = read
        self.logger = logger
    }

    func services() -> AppStackServices? {
        lock.withLock {
            if let launched {
                return launched.services
            }
            let services = readServices()
            launched = Launched(services: services)
            return services
        }
    }
}

/// What the app read at launch, `nil` services included.
private struct Launched {
    let services: AppStackServices?
}

private extension StackServicesStore {
    func readServices() -> AppStackServices? {
        let services: StackServices
        do {
            services = try read()
        } catch {
            logger.error("[truapi] the app cannot read its services from the stack: \(error)")
            return nil
        }

        guard let usable = AppStackServices(services) else {
            logger.error("[truapi] the stack names a service that is not a URL: \(services)")
            return nil
        }
        return usable
    }
}
