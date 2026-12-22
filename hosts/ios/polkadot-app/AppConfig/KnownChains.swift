import Foundation
import SubstrateSdk

/// The People and Asset Hub chain ids from the `chainIds` of the build configs, the same in every environment. They
/// are repeated here for the notification extension, which has no bundled stack to read them from.
enum KnownChainId {
    static let people = "people"
    static let assetHub = "asset-hub"
}
