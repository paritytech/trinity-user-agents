import Foundation

/// How far a surface has been stepped down for going over its GPU budget, cheapest last.
public enum GPUBudgetLevel: Int, CaseIterable, Comparable, Sendable {
    case full
    case halfRate
    case threeQuarterScale
    case halfScale
    case plain

    public static func < (lhs: GPUBudgetLevel, rhs: GPUBudgetLevel) -> Bool {
        lhs.rawValue < rhs.rawValue
    }
}

/// What the frame policy decides from, for one surface.
public struct GPUFramePolicyInputs: Equatable, Sendable {
    public var isVisible: Bool
    public var isAppActive: Bool
    public var reduceMotion: Bool
    public var lowPower: Bool
    public var thermalState: ProcessInfo.ThermalState
    public var budgetLevel: GPUBudgetLevel

    public init(
        isVisible: Bool = true,
        isAppActive: Bool = true,
        reduceMotion: Bool = false,
        lowPower: Bool = false,
        thermalState: ProcessInfo.ThermalState = .nominal,
        budgetLevel: GPUBudgetLevel = .full
    ) {
        self.isVisible = isVisible
        self.isAppActive = isAppActive
        self.reduceMotion = reduceMotion
        self.lowPower = lowPower
        self.thermalState = thermalState
        self.budgetLevel = budgetLevel
    }
}

/// How one surface draws.
public struct GPUFrameDecision: Equatable, Sendable {
    public let isRunning: Bool
    public let framesPerSecond: Int
    public let resolutionScale: Double
    public let motionEnabled: Bool
    /// The renderable reads time 0 and no motion, and the surface draws one still frame.
    public let timeFrozen: Bool
    /// Over budget at the cheapest step: the surface stops drawing for good.
    public let goesPlain: Bool
}

/// The one rule every surface draws by: when, how often and at what resolution.
public enum GPUFramePolicy {
    private static let fullFramesPerSecond = 60
    private static let reducedFramesPerSecond = 30
    private static let criticalThermalScale = 0.5

    public static func decision(for inputs: GPUFramePolicyInputs) -> GPUFrameDecision {
        let goesPlain = inputs.budgetLevel == .plain
        return GPUFrameDecision(
            isRunning: inputs.isVisible && inputs.isAppActive && !goesPlain,
            framesPerSecond: framesPerSecond(for: inputs),
            resolutionScale: resolutionScale(for: inputs),
            motionEnabled: !inputs.reduceMotion && !goesPlain,
            timeFrozen: inputs.reduceMotion,
            goesPlain: goesPlain
        )
    }
}

private extension GPUFramePolicy {
    static func framesPerSecond(for inputs: GPUFramePolicyInputs) -> Int {
        let isCapped = inputs.lowPower
            || inputs.thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue
            || inputs.budgetLevel >= .halfRate
        return isCapped ? reducedFramesPerSecond : fullFramesPerSecond
    }

    static func resolutionScale(for inputs: GPUFramePolicyInputs) -> Double {
        let thermalScale = inputs.thermalState == .critical ? criticalThermalScale : 1
        let budgetScale: Double =
            switch inputs.budgetLevel {
            case .full,
                 .halfRate:
                1
            case .threeQuarterScale:
                0.75
            case .halfScale,
                 .plain:
                0.5
            }
        return min(thermalScale, budgetScale)
    }
}

/// Steps a surface down when its frames keep going over the GPU budget, and back up after a calm period.
/// Going plain lasts for the life of the tracker.
public struct GPUBudgetTracker: Equatable, Sendable {
    public static let overBudgetMilliseconds = 30.0
    /// A few slow frames are a hitch, not a trend.
    public static let overBudgetFrames = 10
    public static let calmMilliseconds = 15.0
    public static let calmPeriod: TimeInterval = 5

    public private(set) var level: GPUBudgetLevel = .full

    private var consecutiveOverBudget = 0
    private var calmSince: TimeInterval?

    public init() {}

    /// Returns whether the level changed. `time` is any monotonic clock, in seconds.
    @discardableResult
    public mutating func record(gpuMilliseconds: Double, at time: TimeInterval) -> Bool {
        guard level != .plain else { return false }

        if gpuMilliseconds > Self.overBudgetMilliseconds {
            return recordOverBudget()
        }
        consecutiveOverBudget = 0
        guard gpuMilliseconds < Self.calmMilliseconds else {
            calmSince = nil
            return false
        }
        return recordCalm(at: time)
    }
}

private extension GPUBudgetTracker {
    mutating func recordOverBudget() -> Bool {
        calmSince = nil
        consecutiveOverBudget += 1
        guard consecutiveOverBudget >= Self.overBudgetFrames,
              let lower = GPUBudgetLevel(rawValue: level.rawValue + 1)
        else { return false }
        consecutiveOverBudget = 0
        level = lower
        return true
    }

    mutating func recordCalm(at time: TimeInterval) -> Bool {
        guard let calmSince else {
            calmSince = time
            return false
        }
        guard time - calmSince >= Self.calmPeriod,
              let higher = GPUBudgetLevel(rawValue: level.rawValue - 1)
        else { return false }
        self.calmSince = time
        level = higher
        return true
    }
}
