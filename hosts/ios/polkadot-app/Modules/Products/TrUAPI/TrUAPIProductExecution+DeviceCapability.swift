import Foundation
import Products
import TrUAPIHost

extension TrUAPIProductExecutionProtocol {
    /// Native Media owns camera and microphone capture. Motion still needs a
    /// product decision within WebKit's own permission callback.
    func makeDeviceCapabilityHandler() -> JSDeviceCapabilityHandler {
        { capability in
            guard case .motion = capability else { return .denied }
            return try await self.authorizeDevicePermission(.motion) ? .allowed : .denied
        }
    }
}
