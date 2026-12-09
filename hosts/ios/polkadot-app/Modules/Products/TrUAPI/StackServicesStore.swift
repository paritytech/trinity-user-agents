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

    /// The same services as the core gave them, for each runtime to check the copy it starts from against.
    func launchServices() -> StackServices?
}

/// Reads, once per launch, the services of the stack the core will start from, as
/// `BundledStack.launchServices(databaseDirectory:)` gives them. The app keeps them for the run, as features such as
/// Coinage capture them when they start. A newer copy that names others runs from the next start, and the core's
/// stack status asks the user to restart. Each runtime gets them too, so one built later in the run on a copy that
/// names others asks for the restart as well.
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
        launch().services
    }

    func launchServices() -> StackServices? {
        launch().read
    }
}

/// What the app read at launch, failures included.
private struct Launched {
    let read: StackServices?
    let services: AppStackServices?
}

private extension StackServicesStore {
    func launch() -> Launched {
        lock.withLock {
            if let launched {
                return launched
            }
            let firstRead = readOnce()
            launched = firstRead
            return firstRead
        }
    }

    func readOnce() -> Launched {
        let services: StackServices
        do {
            services = try read()
        } catch {
            logger.error("[truapi] the app cannot read its services from the stack: \(error)")
            return Launched(read: nil, services: nil)
        }

        guard let usable = AppStackServices(services) else {
            logger.error("[truapi] the stack names a service that is not a URL: \(services)")
            return Launched(read: services, services: nil)
        }
        return Launched(read: services, services: usable)
    }
}
