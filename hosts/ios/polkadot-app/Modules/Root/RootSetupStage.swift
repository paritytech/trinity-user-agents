import Foundation

/// The part of setup a configuration failure is attributed to.
enum RootSetupStage: Equatable {
    case config
    case chains
    case tld
    /// The services and contracts the app reads at launch from the stack the core starts from.
    case services
}
