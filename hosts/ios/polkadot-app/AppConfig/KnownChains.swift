import Foundation
import SubstrateSdk

/// The People and Asset Hub chain ids from the `chainIds` of the build config each environment bundles. They are
/// repeated here for the notification extension, which has no bundled stack to read them from.
enum KnownChainId {
    #if UNSTABLE
        static let people = "preview-people"
        static let assetHub = "preview-ah"
    #elseif NIGHTLY || SAFETYNET
        static let people = "nightly-people"
        static let assetHub = "nightly-ah"
    #else
        static let people = "release-people"
        static let assetHub = "release-ah"
    #endif
}
