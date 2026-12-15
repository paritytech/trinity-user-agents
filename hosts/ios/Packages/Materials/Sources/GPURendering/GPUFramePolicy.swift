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
public extension GPUFramePolicyInputs {
    var decision: GPUFrameDecision {
        let goesPlain = budgetLevel == .plain
        return GPUFrameDecision(
            isRunning: isVisible && isAppActive && !goesPlain,
            framesPerSecond: framesPerSecond,
            resolutionScale: resolutionScale,
            motionEnabled: !reduceMotion && !goesPlain,
            timeFrozen: reduceMotion,
            goesPlain: goesPlain
        )
    }
}

private extension GPUFramePolicyInputs {
    static let fullFramesPerSecond = 60
    static let reducedFramesPerSecond = 30
    static let criticalThermalScale = 0.5

    var framesPerSecond: Int {
        let isCapped = lowPower
            || thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue
            || budgetLevel >= .halfRate
        return isCapped ? Self.reducedFramesPerSecond : Self.fullFramesPerSecond
    }

    var resolutionScale: Double {
        let thermalScale = thermalState == .critical ? Self.criticalThermalScale : 1
        let budgetScale: Double =
            switch budgetLevel {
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
/// A frame is over budget when its GPU time exceeds its frame interval, and calm when it is under half of it.
/// Each step down that directly follows a step up doubles the calm period, up to 60 seconds.
/// Going plain lasts for the life of the tracker.
public struct GPUBudgetTracker: Equatable, Sendable {
    /// A few slow frames are a hitch, not a trend.
    static let overBudgetFrames = 10
    static let initialCalmPeriod: TimeInterval = 5
    private static let maximumCalmPeriod: TimeInterval = 60

    public private(set) var level: GPUBudgetLevel = .full

    private var consecutiveOverBudget = 0
    private var calmSince: TimeInterval?
    private var calmPeriod = GPUBudgetTracker.initialCalmPeriod
    private var lastChangeWasStepUp = false

    public init() {}

    /// Returns whether the level changed. `time` is any monotonic clock, in seconds. `frameMilliseconds` is the
    /// frame interval the surface draws at.
    @discardableResult
    public mutating func record(gpuMilliseconds: Double, frameMilliseconds: Double, at time: TimeInterval) -> Bool {
        guard level != .plain else { return false }

        if gpuMilliseconds > frameMilliseconds {
            return recordOverBudget()
        }
        consecutiveOverBudget = 0
        guard gpuMilliseconds < frameMilliseconds / 2 else {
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
        if lastChangeWasStepUp {
            calmPeriod = min(calmPeriod * 2, Self.maximumCalmPeriod)
        }
        lastChangeWasStepUp = false
        level = lower
        return true
    }

    mutating func recordCalm(at time: TimeInterval) -> Bool {
        guard let calmSince else {
            calmSince = time
            return false
        }
        guard time - calmSince >= calmPeriod,
              let higher = GPUBudgetLevel(rawValue: level.rawValue - 1)
        else { return false }
        self.calmSince = time
        lastChangeWasStepUp = true
        level = higher
        return true
    }
}
