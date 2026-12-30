import UIKit

@MainActor
public protocol ApplicationStateProviding {
    var applicationState: UIApplication.State { get }
}

extension UIApplication: ApplicationStateProviding {}
