import Foundation

/// A reason the Docklet stays shown. While any holds, the auto-hide does nothing.
enum DockletHideBlocker: Hashable {
    /// A search, scan or shelf panel is open.
    case panelOpen
    /// The keyboard is up.
    case keyboardUp
    /// A drag or a settle is moving the Docklet.
    case motionRunning
    /// The Docklet is not shown, so it is already tucked or hidden.
    case notShown
    /// A tip about the tucked Docklet is on screen.
    case tipShown
    /// VoiceOver is running. The auto-hide never tucks the Docklet while it is on.
    case voiceOver
    /// The user keeps the Docklet always shown.
    case alwaysShown
    /// Settings is open over the Docklet. A touch in it is not a touch beside the bar.
    case settingsOpen
}

/// When the Docklet tucks itself. The first outside touch tucks it at once. Every touch and key press restarts an
/// idle countdown, and the Docklet tucks when the countdown runs out. Times are passed in, so the type reads no clock.
struct DockletAutoHide {
    /// Seconds without a touch or key press after which the Docklet tucks.
    static let idleSeconds: TimeInterval = 3

    private var blockers: Set<DockletHideBlocker> = []
    /// The time of the latest touch or key press.
    private var lastActivity: TimeInterval
    /// When a pending hide is due: at once for an outside touch, or at the time `hide(at:)` was given.
    private var pendingHide: TimeInterval?

    init(startedAt time: TimeInterval) {
        lastActivity = time
    }

    /// The time the Docklet tucks, or nil while a blocker holds it.
    var deadline: TimeInterval? {
        guard blockers.isEmpty else {
            return nil
        }
        return pendingHide ?? lastActivity + Self.idleSeconds
    }

    /// Whether the Docklet should tuck at `time`.
    func isDue(at time: TimeInterval) -> Bool {
        guard let deadline else {
            return false
        }
        return deadline <= time
    }

    /// A touch on the Docklet cancels a pending hide. An outside touch makes one due at once unless a blocker holds.
    mutating func touch(isOnDocklet: Bool, at time: TimeInterval) {
        lastActivity = time
        if isOnDocklet {
            pendingHide = nil
        } else {
            hide(at: time)
        }
    }

    /// Makes a hide due at `time` unless a blocker holds. A hide already due sooner stays.
    mutating func hide(at time: TimeInterval) {
        guard blockers.isEmpty else {
            return
        }
        pendingHide = min(pendingHide ?? time, time)
    }

    mutating func keyPress(at time: TimeInterval) {
        lastActivity = time
    }

    /// Holding a blocker drops a pending hide. Clearing the last blocker restarts the idle countdown
    /// at `time`, so a blocked stretch never counts as idle time.
    mutating func setBlocked(_ blocker: DockletHideBlocker, _ isBlocked: Bool, at time: TimeInterval) {
        guard isBlocked else {
            if blockers.remove(blocker) != nil, blockers.isEmpty {
                lastActivity = time
            }
            return
        }
        blockers.insert(blocker)
        pendingHide = nil
    }
}
