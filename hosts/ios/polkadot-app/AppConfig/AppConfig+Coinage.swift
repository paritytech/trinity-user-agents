import Foundation
import Coinage
import TrUAPIHost

extension AppConfig {
    enum Coinage {
        static var instanceId: CoinageInstanceId {
            TrUAPIBundledStack.services.services.coinageInstance
        }
    }
}
