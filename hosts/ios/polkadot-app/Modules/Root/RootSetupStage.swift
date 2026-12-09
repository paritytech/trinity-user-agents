import Foundation

/// The part of setup a configuration failure is attributed to.
enum RootSetupStage: Equatable {
    case config
    case chains
    case tld
    /// The services and contracts the app reads from the bundled stack at launch.
    case services
}
