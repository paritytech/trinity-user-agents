import Foundation

public enum AssetType: String {
    case native
    case statemine
    case orml
    case ormlHydrationEvm = "orml-hydration-evm"

    public init?(rawType: String?) {
        if let rawType {
            self.init(rawValue: rawType)
        } else {
            self = .native
        }
    }
}
