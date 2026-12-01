import Foundation
import os
import UIKit

/// What the system reports about the app and device at one moment.
public struct GPUSystemReadings: Sendable {
    public var isAppActive: Bool
    public var reduceMotion: Bool
    public var lowPower: Bool
    public var thermalState: ProcessInfo.ThermalState

    public init(isAppActive: Bool, reduceMotion: Bool, lowPower: Bool, thermalState: ProcessInfo.ThermalState) {
        self.isAppActive = isAppActive
        self.reduceMotion = reduceMotion
        self.lowPower = lowPower
        self.thermalState = thermalState
    }

    /// The app and device as the system reports them now.
    @MainActor
    public static var current: GPUSystemReadings {
        GPUSystemReadings(
            isAppActive: UIApplication.shared.applicationState == .active,
            reduceMotion: UIAccessibility.isReduceMotionEnabled,
            lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled,
            thermalState: ProcessInfo.processInfo.thermalState
        )
    }
}

/// The device state every GPU surface's frame policy decides from, kept current from system notifications.
@MainActor
public final class GPUSystemState {
    public static let shared = GPUSystemState()

    public private(set) var isAppActive: Bool
    public private(set) var reduceMotion: Bool
    public private(set) var lowPower: Bool
    public private(set) var thermalState: ProcessInfo.ThermalState

    private let readings: @MainActor () -> GPUSystemReadings
    private let observers = OSAllocatedUnfairLock(initialState: [UUID: @MainActor () -> Void]())
    private let center: NotificationCenter
    private nonisolated(unsafe) var notifications: [NSObjectProtocol] = []

    public init(
        center: NotificationCenter = .default,
        readings: @escaping @MainActor () -> GPUSystemReadings = { GPUSystemReadings.current }
    ) {
        let initial = readings()
        isAppActive = initial.isAppActive
        reduceMotion = initial.reduceMotion
        lowPower = initial.lowPower
        thermalState = initial.thermalState
        self.readings = readings
        self.center = center

        // Set rather than read: the application state still reads active while resigning is delivered.
        listen(UIApplication.didBecomeActiveNotification, on: center) { $0.isAppActive = true }
        listen(UIApplication.willResignActiveNotification, on: center) { $0.isAppActive = false }
        listen(UIAccessibility.reduceMotionStatusDidChangeNotification, on: center) {
            $0.reduceMotion = $0.readings().reduceMotion
        }
        listen(.NSProcessInfoPowerStateDidChange, on: center) {
            $0.lowPower = $0.readings().lowPower
        }
        listen(ProcessInfo.thermalStateDidChangeNotification, on: center) {
            $0.thermalState = $0.readings().thermalState
        }
    }

    deinit {
        notifications.forEach { center.removeObserver($0) }
    }

    /// Calls `onChange` after each system change until the returned token is released.
    public func observe(_ onChange: @escaping @MainActor () -> Void) -> GPUSystemStateToken {
        let id = UUID()
        let registry = observers
        registry.withLock { $0[id] = onChange }

        return GPUSystemStateToken {
            registry.withLock { $0[id] = nil }
        }
    }

    public func policyInputs(isVisible: Bool, budgetLevel: GPUBudgetLevel = .full) -> GPUFramePolicyInputs {
        GPUFramePolicyInputs(
            isVisible: isVisible,
            isAppActive: isAppActive,
            reduceMotion: reduceMotion,
            lowPower: lowPower,
            thermalState: thermalState,
            budgetLevel: budgetLevel
        )
    }
}

private extension GPUSystemState {
    func listen(
        _ name: Notification.Name,
        on center: NotificationCenter,
        update: @escaping @MainActor (GPUSystemState) -> Void
    ) {
        let observer = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }

                update(self)
                self.notify()
            }
        }
        notifications.append(observer)
    }

    func notify() {
        let current = observers.withLock { Array($0.values) }
        current.forEach { $0() }
    }
}

/// Keeps an observer of ``GPUSystemState`` subscribed for as long as it is held.
public final class GPUSystemStateToken {
    private let release: @Sendable () -> Void

    init(release: @escaping @Sendable () -> Void) {
        self.release = release
    }

    deinit {
        release()
    }
}
