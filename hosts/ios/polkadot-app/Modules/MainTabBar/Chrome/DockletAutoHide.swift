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
    /// The Settings tab is selected. A touch in it is not a touch beside the bar, but a scheduled hide still tucks it.
    case settingsTab
    /// Settings covers the Docklet as a sheet.
    case settingsSheet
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

    /// The time the Docklet tucks, or nil while a blocker holds it. On the Settings tab only a scheduled hide is due.
    var deadline: TimeInterval? {
        if blockers.isEmpty {
            return pendingHide ?? lastActivity + Self.idleSeconds
        }
        return blockers == [.settingsTab] ? pendingHide : nil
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
        } else if blockers.isEmpty {
            pendingHide = min(pendingHide ?? time, time)
        }
    }

    /// Makes a hide due at `time` unless a blocker other than the Settings tab holds. A hide already due sooner stays.
    mutating func hide(at time: TimeInterval) {
        guard !isBlocked(ignoring: [.settingsTab]) else {
            return
        }
        pendingHide = min(pendingHide ?? time, time)
    }

    /// Whether a blocker outside `ignored` holds.
    func isBlocked(ignoring ignored: Set<DockletHideBlocker>) -> Bool {
        !blockers.subtracting(ignored).isEmpty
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
        if blockers.insert(blocker).inserted {
            pendingHide = nil
        }
    }
}
