import Foundation
import Individuality
import Operation_iOS
import Products
import TrUAPIHost

protocol SSORekeyApplying: Sendable {
    /// Store `host` on `device`'s keys in place of its current ones. A host already moved is left as it is.
    func applyRekey(from host: PolkadotSignInHost, to device: PairedSsoPeer) async
}

/// Moves the host last, so a move cut short is redone in full the next time the core reports the change.
final class SSORekeyApplier: @unchecked Sendable, SSORekeyApplying {
    private let hostRepository: AnyDataProviderRepository<PolkadotSignInHost>
    private let localDeviceRepository: AnyDataProviderRepository<Chat.LocalDevice>
    private let sssManager: any AllowanceManaging<StatementStoreAllowanceHolder>
    private let injectedBroadcaster: DeviceMessageBroadcasting?
    private let logger: LoggerProtocol

    init(
        sssManager: any AllowanceManaging<StatementStoreAllowanceHolder>,
        hostRepositoryFactory: PolkadotSignInHostRepositoryMaking = PolkadotSignInHostRepositoryFactory(),
        localDeviceRepositoryFactory: LocalDeviceRepositoryMaking = LocalDeviceRepositoryFactory(),
        deviceMessageBroadcaster: DeviceMessageBroadcasting? = nil,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.sssManager = sssManager
        hostRepository = hostRepositoryFactory.createRepository(forFilter: nil)
        localDeviceRepository = localDeviceRepositoryFactory.createRepository(forFilter: nil)
        injectedBroadcaster = deviceMessageBroadcaster
        self.logger = logger
    }

    func applyRekey(from host: PolkadotSignInHost, to device: PairedSsoPeer) async {
        let rekeyed = host.onKeys(of: device)

        do {
            guard try await storedHost(host.identifier) != nil else {
                logger.debug("Host \(host.name) already moved to its new keys")
                return
            }
        } catch {
            logger.error("Failed to read host \(host.name): \(error)")
            return
        }

        await moveAllowance(of: host, to: rekeyed)
        await moveLocalDevice(of: host, to: rekeyed)
        await broadcastRekey(of: host, to: rekeyed)

        do {
            try await hostRepository.saveOperation({ [rekeyed] }, { [host.identifier] }).asyncExecute()
            logger.debug("Moved host \(host.name) to its new keys")
        } catch {
            logger.error("Failed to move host \(host.name) to its new keys: \(error)")
        }
    }
}

private extension SSORekeyApplier {
    func storedHost(_ identifier: String) async throws -> PolkadotSignInHost? {
        try await hostRepository
            .fetchOperation(by: { identifier }, options: RepositoryFetchOptions())
            .asyncExecute()
    }

    /// The core registers the new keys' allowance for the current period only; this app renews device
    /// allowances itself, so it takes over the new account and stops renewing the old one.
    func moveAllowance(of host: PolkadotSignInHost, to rekeyed: PolkadotSignInHost) async {
        do {
            try await sssManager.allocate(
                holder: .remote(accountId: rekeyed.accountId),
                policy: .ignore,
                priority: .high,
                domain: .device
            )
            try await sssManager.release(with: .accountIds([host.accountId]))
        } catch {
            logger.error("Failed to move the allowance of host \(host.name): \(error)")
        }
    }

    func moveLocalDevice(of host: PolkadotSignInHost, to rekeyed: PolkadotSignInHost) async {
        let oldIdentifier = host.accountId.toHex()

        do {
            guard let device = try await localDeviceRepository
                .fetchOperation(by: { oldIdentifier }, options: RepositoryFetchOptions())
                .asyncExecute()
            else {
                return
            }
            let moved = Chat.LocalDevice(
                statementAccountId: rekeyed.accountId,
                encryptionPublicKey: rekeyed.publicKey,
                hostName: device.hostName,
                createdAt: device.createdAt,
                hostVersion: device.hostVersion,
                osType: device.osType,
                osVersion: device.osVersion
            )
            try await localDeviceRepository.saveOperation({ [moved] }, { [oldIdentifier] }).asyncExecute()
            logger.debug("Moved local device for host \(host.name)")
        } catch {
            logger.error("Failed to move local device for host \(host.name): \(error)")
        }
    }

    func broadcastRekey(of host: PolkadotSignInHost, to rekeyed: PolkadotSignInHost) async {
        let broadcaster = injectedBroadcaster ?? MultideviceComponentFactory.makeDeviceMessageBroadcaster()

        do {
            try await broadcaster.broadcastDeviceRemoved(statementAccountId: host.accountId)
            try await broadcaster.broadcastDeviceAdded(
                statementAccountId: rekeyed.accountId,
                encryptionPublicKey: rekeyed.publicKey
            )
            logger.debug("Broadcast the new keys of host \(host.name)")
        } catch {
            logger.error("Failed to broadcast the new keys of host \(host.name): \(error)")
        }
    }
}
