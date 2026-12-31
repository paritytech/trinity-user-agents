import Foundation
import FoundationExt
import UniqueDevice
import MessageExchangeKit
import SubstrateSdk
import NovaCrypto
import KeyDerivation
import Keystore_iOS
import Operation_iOS
import Products
import Individuality
import StatementStore

protocol MessageExchangeCoordinatorMaking {
    func makeChatCoordinator(pairedHosts: any PairedHostsProviding) throws -> MessageExchangeChatCoordinating
}

final class MessageExchangeCoordinatorFactory {
    private let entropyManager: RootEntropyManaging
    private let storageFacade: StorageFacadeProtocol
    private let bulletInManager: any AllowanceManaging<AccountId>
    private let statementAccountFunding: StatementAccountFunding
    private let identitySigningFallback: NonPrivateSigningFallbacking
    private let statementStoreMonitor: StatementStoreActivityMonitoring
    private let operationQueue: OperationQueue
    private let logger: LoggerProtocol

    init(
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        bulletInManager: any AllowanceManaging<AccountId>,
        statementAccountFunding: StatementAccountFunding,
        identitySigningFallback: NonPrivateSigningFallbacking,
        statementStoreMonitor: StatementStoreActivityMonitoring,
        operationQueue: OperationQueue = OperationManagerFacade.sharedDefaultQueue,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.entropyManager = entropyManager
        self.storageFacade = storageFacade
        self.bulletInManager = bulletInManager
        self.statementAccountFunding = statementAccountFunding
        self.identitySigningFallback = identitySigningFallback
        self.statementStoreMonitor = statementStoreMonitor
        self.operationQueue = operationQueue
        self.logger = logger
    }
}

extension MessageExchangeCoordinatorFactory: MessageExchangeCoordinatorMaking {
    enum Constants {
        static let maxChatStatementSize = 50 * 1_024
        static let maxDeviceSyncStatementSize = 50 * 1_024
    }

    func makeChatCoordinator(pairedHosts: any PairedHostsProviding) throws -> MessageExchangeChatCoordinating {
        let encryptionManager = ChatEncryptionManager(
            entropyManager: entropyManager
        )

        let signerManager = ChatSignerManager(entropyManager: entropyManager)

        let pushIdFactory = ChatPushIdFactory(
            encryptionManager: encryptionManager,
            signManager: signerManager,
            sessionIdFactory: PeerSessionIdFactory(),
            logger: logger
        )

        let tokenProvider = JWTTokenManager.shared
        let deviceKeyManager = DeviceEncryptionKeyManager.shared
        let compactorFactory = ChatMessageCompactorFactory(
            allowanceManager: bulletInManager,
            logger: logger
        )

        return try MessageExchangeChatCoordinator(
            serviceFactory: MessageExchangeServiceFactory(
                messageExchangeModeProvider: FixedMessageExchangeModeProvider(mode: .multidevice),
                entropyManager: entropyManager,
                deviceEncryptionKeyFactory: MultideviceComponentFactory.makeDeviceEncryptionKeyFactory(
                    deviceEncryptionKeyManager: deviceKeyManager
                ),
                maxStatementSize: Constants.maxChatStatementSize,
                operationQueue: operationQueue,
                logger: logger
            ),
            pushIdFactory: pushIdFactory,
            pushMessageCoder: ChatPushMessageCoder(encryptionManager: encryptionManager),
            notificationPayloadBuilder: ChatNotificationPayloadBuilder(logger: logger),
            messageCompacterFactory: compactorFactory,
            signerResolver: ChatAccountFunding(
                funding: statementAccountFunding,
                signerManager: signerManager,
                identityFallback: identitySigningFallback,
                dateProvider: NowDateProvider(),
                issueDiagnostics: .make(reporter: IssueReportingFacade.shared)
            ),
            tokenProvider: tokenProvider,
            chatContactDataProviderFactory: ChatContactDataProviderFactory(
                repositoryFactory: ChatContactRepositoryFactory(storageFacade: storageFacade),
                operationQueue: operationQueue,
                logger: logger
            ),
            pairedHosts: pairedHosts,
            statementStoreMonitor: statementStoreMonitor
        )
    }
}
