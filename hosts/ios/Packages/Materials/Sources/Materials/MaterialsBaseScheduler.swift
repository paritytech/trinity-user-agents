import Foundation
import UIKit

/// Takes the Base of every Materials node on display frames, so the Bases of many nodes share the main thread instead
/// of stacking into one stall. Visible nodes go first.
@MainActor
public final class MaterialsBaseScheduler {
    @MainActor public static let shared = MaterialsBaseScheduler()

    private struct Request {
        weak var node: AnyObject?
        var isVisible: Bool
        var queuedAt: Int
        var taker: MaterialsBaseTaker
    }

    private let frameLimit: Duration
    private let frameSource: MaterialsBaseFrameSource
    private let now: @MainActor () -> Duration
    private var requests: [Request] = []
    private var holds = 0
    private var frame = 0

    init(
        frameLimit: Duration = .milliseconds(4),
        frameSource: MaterialsBaseFrameSource? = nil,
        now: @escaping @MainActor () -> Duration = { ContinuousClock.now - materialsBaseClockStart }
    ) {
        let source = frameSource ?? MaterialsDisplayLink()
        self.frameLimit = frameLimit
        self.frameSource = source
        self.now = now
        source.onFrame = { [weak self] in self?.runFrame() }
    }

    /// Queues `taker` for `node`. A node that is already queued keeps its place and takes the new taker. A Base drawn
    /// without forcing a commit must wait until the turn that changed its node has committed, so a request runs on the
    /// second frame after it is queued.
    func request(node: AnyObject, isVisible: Bool, taker: MaterialsBaseTaker) {
        if let index = index(of: node) {
            requests[index].isVisible = isVisible
            requests[index].taker = taker
            requests[index].queuedAt = frame
        } else {
            requests.append(Request(node: node, isVisible: isVisible, queuedAt: frame, taker: taker))
        }
        updateFrameSource()
    }

    func cancel(node: AnyObject) {
        requests.removeAll { $0.node === node }
        updateFrameSource()
    }

    /// Changes the visibility of a queued request. It never queues one.
    func setVisible(node: AnyObject, isVisible: Bool) {
        guard let index = index(of: node) else { return }
        requests[index].isVisible = isVisible
        updateFrameSource()
    }

    /// Stops taking Bases until every returned hold is released. Requests keep queuing and run after the last release.
    public func hold() -> MaterialsBaseHold {
        holds += 1
        updateFrameSource()
        return MaterialsBaseHold(scheduler: self)
    }
}

private extension MaterialsBaseScheduler {
    func index(of node: AnyObject) -> Int? {
        requests.firstIndex { $0.node === node }
    }

    /// Runs the visible requests that have waited a full frame, in arrival order. The first always runs; each
    /// further one waits while the frame has spent `frameLimit`. Requests whose node is gone are dropped.
    func runFrame() {
        guard holds == 0 else { return }
        frame += 1
        requests.removeAll { $0.node == nil }
        let frameStart = now()
        let waiting = requests.filter { $0.isVisible && frame > $0.queuedAt + 1 }.compactMap(\.node)
        var startedAny = false
        for node in waiting {
            if startedAny, now() - frameStart >= frameLimit { break }
            guard let index = index(of: node), requests[index].isVisible else { continue }
            requests.remove(at: index).taker.takeBase()
            startedAny = true
        }
        updateFrameSource()
    }

    func updateFrameSource() {
        frameSource.isRunning = holds == 0 && requests.contains { $0.isVisible }
    }

    func releaseHold() {
        holds -= 1
        updateFrameSource()
    }
}

/// A pause in Base taking. Releasing it, or letting it go, resumes the scheduler once no other hold remains.
@MainActor
public final class MaterialsBaseHold {
    private weak var scheduler: MaterialsBaseScheduler?

    init(scheduler: MaterialsBaseScheduler) {
        self.scheduler = scheduler
    }

    isolated deinit {
        scheduler?.releaseHold()
    }
}

private let materialsBaseClockStart = ContinuousClock.now

/// The work the scheduler runs for a queued node: drawing that node's Base.
@MainActor
protocol MaterialsBaseTaker {
    func takeBase()
}

/// The display frames the scheduler takes Bases on. Production uses a display link; tests inject a fake.
@MainActor
protocol MaterialsBaseFrameSource: AnyObject {
    /// Called once per display frame, after Core Animation commits, while running.
    var onFrame: (@MainActor () -> Void)? { get set }
    var isRunning: Bool { get set }
}

/// A display link that is created on first run and paused, not removed, between runs. Invalidated with its owner.
@MainActor
private final class MaterialsDisplayLink: MaterialsBaseFrameSource {
    var onFrame: (@MainActor () -> Void)?
    private var link: CADisplayLink?

    isolated deinit {
        link?.invalidate()
    }

    var isRunning: Bool {
        get { link.map { !$0.isPaused } ?? false }
        set {
            if newValue {
                displayLink().isPaused = false
            } else {
                link?.isPaused = true
            }
        }
    }

    private func displayLink() -> CADisplayLink {
        if let link { return link }
        let created = CADisplayLink(
            target: MaterialsDisplayLinkTarget(owner: self),
            selector: #selector(MaterialsDisplayLinkTarget.fire(_:))
        )
        created.add(to: .main, forMode: .common)
        link = created
        return created
    }
}

/// The display link retains its target, so the target holds its owner weakly.
@MainActor
private final class MaterialsDisplayLinkTarget: NSObject {
    private weak var owner: MaterialsDisplayLink?

    init(owner: MaterialsDisplayLink) {
        self.owner = owner
    }

    @objc func fire(_: CADisplayLink) {
        owner?.onFrame?()
    }
}
