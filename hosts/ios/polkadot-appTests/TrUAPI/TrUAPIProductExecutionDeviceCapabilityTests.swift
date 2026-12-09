import Foundation
import Testing
import Products
import TrUAPIHost
@testable import polkadot_app

struct TrUAPIProductExecutionDeviceCapabilityTests {
    @Test(arguments: [JSDeviceCapability.camera, .microphone])
    func rawCaptureDoesNotUseProductConsent(capability: JSDeviceCapability) async throws {
        let execution = MockProductExecution()
        execution.devicePermissionGranted = true
        let handler = execution.makeDeviceCapabilityHandler()

        #expect(try await handler(capability) == .denied)
        #expect(execution.devicePermissionRequests.isEmpty)
    }

    @Test(arguments: [true, false])
    func motionResolvesThroughProductDecision(granted: Bool) async throws {
        let execution = MockProductExecution()
        execution.devicePermissionGranted = granted
        let handler = execution.makeDeviceCapabilityHandler()

        #expect(try await handler(.motion) == (granted ? .allowed : .denied))
        #expect(execution.devicePermissionRequests == [.motion])
    }
}
