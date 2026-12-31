@testable import polkadot_app
import AsyncExtensions
import Foundation
import Foundation_iOS
import MessageExchangeKit
import SubstrateSdk
import TrUAPIHost

private let ownSignKeyId = try! WalletDerivationPath.main(in: TestStacks.paseoNextV2())

extension PairedHost {
    static func desktop(accountId: Data, pairingId: PairingId = 1, pairedAt: UInt64 = 0) -> PairedHost {
        PairedHost(
            pairingId: pairingId,
            peer: PairedSsoPeer(
                statementAccountId: accountId,
                encryptionPublicKey: Data(repeating: 4, count: 32)
            ),
            metadata: PairingProposalMetadata(
                hostName: "Polkadot Desktop",
                hostVersion: nil,
                platformType: nil,
                platformVersion: nil,
                stack: nil
            ),
            pairedAt: pairedAt
        )
    }
}

extension DeviceSyncExchangeTests {
    func makeSession(
        peerAccountId: Data,
        pairingId: PairingId = 1,
        initialCheckpoint: UInt64? = nil,
        flow: MockDevicePeerConnectionFlow,
        failureRecorder: DeviceSyncFailureRecorder? = nil,
        remoteContactResolver: RemoteContactResolving = MockRemoteContactResolver(result: .success(nil)),
        pairedHosts: any PairedHostsProviding = MockPairedHosts(),
        contactRepositoryFactory: ChatContactRepositoryMaking = MockChatContactRepositoryFactory(),
        messageRepositoryFactory: ChatMessageRepositoryMaking = MockChatMessageRepositoryFactory(),
        removedChatRepositoryFactory: RemovedChatRepositoryMaking = MockRemovedChatRepositoryFactory(),
        dateProvider: MockDateProvider = MockDateProvider(now: Date(timeIntervalSince1970: 1_700_000_000.625)),
        ackTimeout: Duration = .seconds(3_600),
        sleep: @escaping DeviceSyncSleep = liveDeviceSyncSleep,
        entityChunker: DeviceSyncEntityChunker = .init(),
        fileTransferFactory: (any DeviceSyncFileTransferMaking)? = nil
    ) -> DeviceSyncExchange {
        let storageFacade = UserDataStorageTestFacade()
        return DeviceSyncExchange(
            peer: .init(
                statementAccountId: peerAccountId,
                pairingId: pairingId,
                initialCheckpoint: initialCheckpoint
            ),
            flow: flow,
            dependencies: .init(
                remoteContactResolver: remoteContactResolver,
                noContactStrategy: DeviceSyncRetryOnceNoContactStrategy(),
                pairedHosts: pairedHosts,
                contactRepositoryFactory: contactRepositoryFactory,
                chatRepositoryFactory: MockChatRepositoryFactory(),
                messageRepositoryFactory: messageRepositoryFactory,
                removedChatRepositoryFactory: removedChatRepositoryFactory,
                contactDataProviderFactory: MockChatContactDataProviderFactory(),
                messageDataProviderFactory: MockChatMessageDataProviderFactory(),
                ownSignKeyIds: [ownSignKeyId],
                contactsStorageService: ContactsLocalStorageService(
                    storageFacade: storageFacade,
                    logger: MockLogger()
                ),
                notificationsCleaner: StubPushNotificationsCleaner(),
                storageFacade: storageFacade,
                updateIdProvider: MockDeviceSyncUpdateIdProvider(),
                chatStateCollector: EmptyChatStateCollector(),
                chatStateApplier: EmptyChatStateApplier(),
                coinageStateCollector: EmptyCoinageStateCollector(),
                coinageStateApplier: EmptyCoinageStateApplier(),
                fileTransferFactory: fileTransferFactory,
                dateProvider: dateProvider
            ),
            peerLogger: MockLogger(),
            behavior: .init(
                ackTimeout: ackTimeout,
                sleep: sleep,
                entityChunker: entityChunker
            ),
            handlers: .init(
                failure: { failure in
                    await failureRecorder?.record(accountId: peerAccountId, failure: failure)
                }
            )
        )
    }
}

private struct EmptyChatStateCollector: DeviceSyncChatStateCollecting {
    func collect(after _: Date?) async throws -> [Chat.DeviceSyncEntity] { [] }
    func count(after _: Date?) async throws -> Int { 0 }
    func collectSeenStates(after _: Date?) async throws -> [Chat.DeviceSyncEntity] { [] }
    func countSeenStates(after _: Date?) async throws -> Int { 0 }
}

private struct EmptyChatStateApplier: DeviceSyncChatStateApplying {
    func applyBlockStates(_: [Chat.DeviceSyncChatBlockState]) async throws {}
    func applyIncomingRequests(_: [Chat.DeviceSyncIncomingChatRequest]) async throws {}
    func applyIncomingStatusUpdates(_: [Chat.DeviceSyncIncomingRequestStatusUpdate]) async throws {}
    func applyOutgoingRequests(_: [Chat.DeviceSyncOutgoingChatRequest]) async throws {}
    func applyOutgoingStatusUpdates(_: [Chat.DeviceSyncOutgoingRequestStatusUpdate]) async throws {}
    func applyContactDeviceChanges(_: [Chat.DeviceSyncContactDeviceChange]) async throws {}
    func applySeenStates(_: [Chat.DeviceSyncChatSeenState]) async throws {}
}

private struct EmptyCoinageStateCollector: DeviceSyncCoinageStateCollecting {
    func collect(after _: Date?) async throws -> [Chat.DeviceSyncEntity] { [] }
    func count(after _: Date?) async throws -> Int { 0 }
}

struct EmptyCoinageStateApplier: DeviceSyncCoinageStateApplying {
    func applyHandedOffCoins(_: [Chat.DeviceSyncHandedOffCoin]) async throws {}
    func applyTransferStates(
        _: [Chat.DeviceSyncCoinageMessageStatusUpdate]
    ) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] { [] }
}
