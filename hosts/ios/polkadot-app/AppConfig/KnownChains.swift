import Foundation
import SubstrateSdk

/// The ids of the chains the app uses. A chain's id is its role in the Trinity stack, the same in every environment.
enum KnownChainId {
    static let relay = "Relay"
    static let people = "People"
    static let assetHub = "AssetHub"
    static let bulletin = "Bulletin"
}
