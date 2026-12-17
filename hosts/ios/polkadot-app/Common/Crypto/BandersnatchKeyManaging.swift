import Foundation
import KeyDerivation
import TrUAPIHost

extension BandersnatchKeyManager {
    /// Full personhood ring-VRF key: `//{stack personhood id}//index_bytes(0)`.
    static func fullPerson(
        in stack: Stack,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared
    ) -> BandersnatchKeyManager {
        BandersnatchKeyManager(
            entropyDeriver: RingVrfEntropyDeriver(domain: stack.personhoodProductId().rawValue, index: 0),
            entropyManager: entropyManager
        )
    }

    /// Light personhood ring-VRF key: `//{stack personhood id}//index_bytes(1)`.
    static func litePerson(
        in stack: Stack,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared
    ) -> BandersnatchKeyManager {
        BandersnatchKeyManager(
            entropyDeriver: RingVrfEntropyDeriver(domain: stack.personhoodProductId().rawValue, index: 1),
            entropyManager: entropyManager
        )
    }
}
