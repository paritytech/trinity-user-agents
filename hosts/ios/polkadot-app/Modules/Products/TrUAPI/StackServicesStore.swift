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
    /// The services `services` names, each required one it does not name taken from `fallback`. The dotNS contracts
    /// come from one copy, so a registry and a content resolver of different deployments never meet. `nil` when
    /// neither names a required one.
    init?(_ services: StackServices, missingFrom fallback: StackServices? = nil) {
        func url(_ urls: (StackServices) -> [String]) -> URL? {
            urls(services).first.flatMap(URL.init(string:))
                ?? fallback.flatMap { urls($0).first.flatMap(URL.init(string:)) }
        }

        let dotNs = services.dotnsContentResolver != nil ? services : fallback
        guard
            let dubUrl = url(\.dub),
            let turnUrl = url(\.turn),
            let ipfsGatewayUrl = url(\.ipfsGateway),
            let dotNsContentResolver = dotNs?.dotnsContentResolver,
            let coinageInstanceId = services.coinageInstance ?? fallback?.coinageInstance
        else {
            return nil
        }

        self.init(
            dubUrl: dubUrl,
            turnUrl: turnUrl,
            ipfsGatewayUrl: ipfsGatewayUrl,
            dotNsContentResolver: dotNsContentResolver,
            dotNsRegistry: dotNs?.dotnsRegistry,
            accountDataStore: services.accountDataStore,
            coinageInstanceId: coinageInstanceId
        )
    }
}

/// The stack's services could not be read, or lack one the app needs.
struct StackServicesUnavailable: Error {}

protocol StackServicesProviding: AnyObject, Sendable {
    /// The services of the stack the core starts from, or `nil` when neither that stack nor the bundled one names
    /// what the app needs.
    func services() -> AppStackServices?

    /// Whether the app runs what it would take from `services`, those of the copy the core runs. True until the app
    /// has read its services, which it then reads from the copy the core stored by then.
    func runs(_ services: StackServices) -> Bool
}

/// Reads, once per launch, the services of the stack the core will start from: the bundled copy, or a newer one an
/// earlier runtime stored. The app keeps them for the run, as features such as Coinage capture them when they start.
/// Once the core runs a copy that names other values for the app, ``runs(_:)`` is false and the app asks for a
/// restart.
///
/// A required service, the dotNS content resolver or the Coinage instance that copy does not name comes from the
/// bundled copy, so the app still starts and its runtime can fetch a copy that replaces the stored one. A content
/// resolver taken from the bundled copy brings its registry along. When the copy cannot be read at all, the app runs
/// on the bundled copy's services. The core database then usually does not open, which stops the runtime too.
final class StackServicesStore: StackServicesProviding, @unchecked Sendable {
    static let shared = StackServicesStore(
        readAtLaunch: {
            try TrUAPIBundledStack.load()
                .readStatus(databaseDirectory: TrUAPIHostRuntimeProvider.coreDatabaseDirectory())
                .services()
        },
        readBundled: { try TrUAPIBundledStack.load().bundledStatus().services() },
        logger: Logger.shared
    )

    private let readAtLaunch: () throws -> StackServices
    private let readBundled: () throws -> StackServices
    private let logger: LoggerProtocol
    private let lock = NSLock()
    private var launch: Launch?

    init(
        readAtLaunch: @escaping () throws -> StackServices,
        readBundled: @escaping () throws -> StackServices,
        logger: LoggerProtocol
    ) {
        self.readAtLaunch = readAtLaunch
        self.readBundled = readBundled
        self.logger = logger
    }

    func services() -> AppStackServices? {
        launched().services
    }

    func runs(_ services: StackServices) -> Bool {
        guard let launch = lock.withLock({ launch }) else {
            return true
        }
        return AppStackServices(services, missingFrom: launch.bundled) == launch.services
    }
}

/// What the app read at launch.
private struct Launch {
    /// The bundled copy's services, which fill in what the copy the core runs does not name.
    let bundled: StackServices?
    let services: AppStackServices?
}

private extension StackServicesStore {
    func launched() -> Launch {
        lock.withLock {
            if let launch {
                return launch
            }
            let read = readLaunch()
            launch = read
            return read
        }
    }

    func readLaunch() -> Launch {
        let bundled = readBundledServices()
        let stored: StackServices
        do {
            stored = try readAtLaunch()
        } catch {
            logger.error("[truapi] the stack the core starts from could not be read, so the app takes its services "
                + "from the bundled one: \(error)")
            return Launch(bundled: bundled, services: bundled.flatMap { usable($0) })
        }

        if let services = AppStackServices(stored) {
            return Launch(bundled: bundled, services: services)
        }
        logger.error("[truapi] the stack the core starts from lacks a service the app needs, so the app takes it "
            + "from the bundled one: \(stored)")
        return Launch(bundled: bundled, services: usable(stored, missingFrom: bundled))
    }

    func readBundledServices() -> StackServices? {
        do {
            return try readBundled()
        } catch {
            logger.error("[truapi] the bundled stack could not be read: \(error)")
            return nil
        }
    }

    func usable(_ services: StackServices, missingFrom fallback: StackServices? = nil) -> AppStackServices? {
        guard let usable = AppStackServices(services, missingFrom: fallback) else {
            logger.error("[truapi] no stack names every service the app needs: \(services)")
            return nil
        }
        return usable
    }
}
