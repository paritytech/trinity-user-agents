import CoreGraphics
import Foundation
import Testing
@testable import PolkadotUI

@MainActor
struct GestureFingerFeedTests {
    private final class Follower {
        var samples: [(WidgetTouchPhase, CGPoint)] = []
    }

    @Test func everyFollowerGetsEachSampleAsSent() {
        let feed = GestureFingerFeed()
        let first = Follower()
        let second = Follower()
        feed.follow(first) { first.samples.append(($0, $1)) }
        feed.follow(second) { second.samples.append(($0, $1)) }

        feed.send(.down, at: CGPoint(x: 10, y: 20))
        feed.send(.move, at: CGPoint(x: 30, y: 20))
        feed.send(.up, at: CGPoint(x: 30, y: 25))

        for follower in [first, second] {
            #expect(follower.samples.map(\.1) == [CGPoint(x: 10, y: 20), CGPoint(x: 30, y: 20), CGPoint(x: 30, y: 25)])
            #expect(follower.samples.map { "\($0.0)" } == ["down", "move", "up"])
        }
    }

    @Test func aFollowerThatLeftHearsNothingMore() {
        let feed = GestureFingerFeed()
        let follower = Follower()
        feed.follow(follower) { follower.samples.append(($0, $1)) }
        feed.send(.down, at: .zero)
        feed.unfollow(follower)
        feed.send(.move, at: CGPoint(x: 5, y: 5))
        #expect(follower.samples.count == 1)
    }

    @Test func samplesArriveOnScreenFromTheGesturesOrigin() {
        let feed = GestureFingerFeed()
        let follower = Follower()
        feed.follow(follower) { follower.samples.append(($0, $1)) }
        feed.origin = CGPoint(x: 16, y: 300)
        feed.send(.down, at: CGPoint(x: 4, y: 5))
        #expect(follower.samples.map(\.1) == [CGPoint(x: 20, y: 305)])
    }

    @Test func followingAgainReplacesTheEarlierHandler() {
        let feed = GestureFingerFeed()
        let follower = Follower()
        var earlier = 0
        feed.follow(follower) { _, _ in earlier += 1 }
        feed.follow(follower) { follower.samples.append(($0, $1)) }
        feed.send(.cancel, at: .zero)
        #expect(earlier == 0)
        #expect(follower.samples.count == 1)
    }

    /// The Materials layers inside draw the trail from what the Touch node's area took, in the node's own frame.
    @Test func aLocationPanSampleReachesTheTouchAreaInTheTouchNodesFrame() {
        // Given
        let feed = GestureFingerFeed()
        feed.origin = CGPoint(x: 16, y: 300)
        let follower = TouchFeedFollower()
        follower.origin = CGPoint(x: 26, y: 340)
        let area = RecordingTouchArea(firing: ["scratched"])
        var fired: [String] = []
        follower.follow(feed, into: area) { fired += $0 }

        // When
        feed.send(.down, at: CGPoint(x: 14, y: 45))
        feed.send(.up, at: CGPoint(x: 24, y: 45))

        // Then
        #expect(area.samples == [
            RecordingTouchArea.Sample(phase: .down, point: CGPoint(x: 4, y: 5)),
            RecordingTouchArea.Sample(phase: .up, point: CGPoint(x: 14, y: 5))
        ])
        #expect(fired == ["scratched", "scratched"])
    }

    /// A card makes a new touch area object on each call, so a follower that did not hold it would lose it at once.
    @Test func theFollowerKeepsTheTouchAreaItWasHanded() {
        // Given
        let feed = GestureFingerFeed()
        let follower = TouchFeedFollower()
        weak var handed: RecordingTouchArea?
        do {
            let area = RecordingTouchArea(firing: [])
            handed = area
            follower.follow(feed, into: area) { _ in }
        }

        // When
        feed.send(.down, at: .zero)

        // Then
        #expect(handed?.samples.count == 1)
    }
}

@MainActor
private final class RecordingTouchArea: WidgetTouchTracking {
    struct Sample: Equatable {
        let phase: WidgetTouchPhase
        let point: CGPoint
    }

    private let firing: [String]
    private(set) var samples: [Sample] = []

    init(firing: [String]) {
        self.firing = firing
    }

    var accessibilityActions: [WidgetTouchAction] { [] }

    func touch(_ phase: WidgetTouchPhase, at point: CGPoint, time _: TimeInterval) -> [String] {
        samples.append(Sample(phase: phase, point: point))
        return firing
    }

    func activate(_: WidgetTouchAction, time _: TimeInterval) -> [String] { [] }
}
