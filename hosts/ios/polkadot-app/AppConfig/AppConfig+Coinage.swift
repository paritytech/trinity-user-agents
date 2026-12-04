import Foundation
import Coinage

extension AppConfig {
    enum Coinage {
        static var instanceId: CoinageInstanceId {
            StackServicesStore.shared.services()!.coinageInstanceId
        }
    }
}
