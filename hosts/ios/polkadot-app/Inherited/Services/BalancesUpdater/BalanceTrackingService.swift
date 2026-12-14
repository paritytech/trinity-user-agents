import Foundation
import SubstrateSdk
import ChainRegistry
import EventCenter

final class BalanceTrackingService {
    private var substrateService: SubstrateAssetsUpdatingService?

    let wallet: MetaAccountModelProtocol
    let chainRegistry: ChainRegistryProtocol
    let operationQueue: OperationQueue
    let eventCenter: EventCenterProtocol
    let logger: LoggerProtocol

    init(
        wallet: MetaAccountModelProtocol,
        chainRegistry: ChainRegistryProtocol,
        operationQueue: OperationQueue,
        eventCenter: EventCenterProtocol,
        logger: LoggerProtocol
    ) {
        self.wallet = wallet
        self.chainRegistry = chainRegistry
        self.operationQueue = operationQueue
        self.eventCenter = eventCenter
        self.logger = logger
    }
}

private extension BalanceTrackingService {
    func setupSubstrateAssetService(
        callBackQueue: DispatchQueue,
        callbackClosure: @escaping BalanceProcessorCallback
    ) {
        let handlingFactory = BalanceRemoteSubscriptionHandlingFactory(
            chainRegistry: chainRegistry,
            balanceUpdateProcessorFactory: CallbackBalanceProcessorFactory(
                callbackQueue: callBackQueue,
                callbackClosure: callbackClosure
            ),
            operationQueue: operationQueue,
            logger: logger
        )

        let balancesService = BalanceRemoteSubscriptionService(
            chainRegistry: chainRegistry,
            subscriptionHandlingFactory: handlingFactory,
            operationQueue: operationQueue,
            logger: logger
        )

        substrateService = SubstrateAssetsUpdatingService(
            selectedAccount: wallet,
            chainRegistry: chainRegistry,
            remoteSubscriptionService: balancesService,
            eventCenter: eventCenter,
            logger: logger
        )

        substrateService?.setup()
    }
}

extension BalanceTrackingService {
    func setup(callBackQueue: DispatchQueue, callbackClosure: @escaping BalanceProcessorCallback) {
        guard substrateService == nil else {
            logger.warning("Already running")
            return
        }

        setupSubstrateAssetService(callBackQueue: callBackQueue, callbackClosure: callbackClosure)
    }

    func throttle() {
        substrateService?.throttle()
        substrateService = nil
    }
}
