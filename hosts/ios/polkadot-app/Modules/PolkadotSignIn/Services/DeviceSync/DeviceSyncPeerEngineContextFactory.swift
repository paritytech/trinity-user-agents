import Foundation
import TrUAPIHost

protocol DeviceSyncPeerEngineContextMaking {
    func makeContext(peerStatementAccountId: Data) -> DeviceSyncPeerEngineContext
}

final class DeviceSyncPeerEngineContextFactory: DeviceSyncPeerEngineContextMaking {
    private let componentFactory: any DeviceSyncPeerComponentMaking
    private let sessionDelegate: any DeviceSyncPeerSessionDelegating
    private let pairedHosts: any PairedHostsProviding
    private let pairingId: PairingId
    private let restartDelayPolicy: DeviceSyncRestartDelayPolicy
    private let peerLogger: LoggerProtocol
    private let sleep: DeviceSyncSleep

    init(
        componentFactory: any DeviceSyncPeerComponentMaking,
        sessionDelegate: any DeviceSyncPeerSessionDelegating,
        pairedHosts: any PairedHostsProviding,
        pairingId: PairingId,
        restartDelayPolicy: DeviceSyncRestartDelayPolicy,
        peerLogger: LoggerProtocol,
        sleep: @escaping DeviceSyncSleep = liveDeviceSyncSleep
    ) {
        self.componentFactory = componentFactory
        self.sessionDelegate = sessionDelegate
        self.pairedHosts = pairedHosts
        self.pairingId = pairingId
        self.restartDelayPolicy = restartDelayPolicy
        self.peerLogger = peerLogger
        self.sleep = sleep
    }

    func makeContext(peerStatementAccountId: Data) -> DeviceSyncPeerEngineContext {
        DeviceSyncPeerEngineContext(
            peerStatementAccountId: peerStatementAccountId,
            componentFactory: componentFactory,
            sessionDelegate: sessionDelegate,
            pairedHosts: pairedHosts,
            pairingId: pairingId,
            restartDelayPolicy: restartDelayPolicy,
            peerLogger: peerLogger,
            sleep: sleep
        )
    }
}
