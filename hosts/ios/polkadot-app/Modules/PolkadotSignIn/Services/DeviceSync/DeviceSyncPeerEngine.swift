import Foundation
import TrUAPIHost

protocol DeviceSyncPeerEngining: AnyObject, Sendable {
    func start() async
    func dispose() async
}

enum DeviceSyncPeerEngineError: Error {
    case dependenciesUnavailable
}

struct DeviceSyncPeerEngineDependencies {
    let componentFactory: any DeviceSyncPeerComponentMaking
    let sessionDelegate: any DeviceSyncPeerSessionDelegating
    let pairedHosts: any PairedHostsProviding
    let pairingId: PairingId
    let restartDelayPolicy: DeviceSyncRestartDelayPolicy
    let peerLogger: LoggerProtocol
    var sleep: DeviceSyncSleep = liveDeviceSyncSleep
}
