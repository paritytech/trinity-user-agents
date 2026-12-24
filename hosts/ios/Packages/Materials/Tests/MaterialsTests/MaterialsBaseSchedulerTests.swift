import Foundation
import Testing
@testable import Materials

/// The scheduler takes each node's Base once per request, in arrival order, within a frame budget, and runs its frame
/// source only while a visible request waits.
@Suite("Materials Base scheduler")
@MainActor
struct MaterialsBaseSchedulerTests {
    @Test func aNodeAskedTwiceBeforeAFrameTakesOneBaseWithTheNewestTaker() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let node = NSObject()

        withExtendedLifetime(node) {
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("first") })
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("second") })
            frames.tickPastWait()

            #expect(recorder.log == ["second"])
        }
    }

    @Test func aRequestWaitsOneFullFrameBeforeItsBaseIsTaken() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let node = NSObject()

        withExtendedLifetime(node) {
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("a") })
            frames.tick()
            #expect(recorder.log == [])

            frames.tick()
            #expect(recorder.log == ["a"])
        }
    }

    @Test func aNewTakerForAQueuedNodeRestartsItsWait() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let node = NSObject()

        withExtendedLifetime(node) {
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("first") })
            frames.tick()
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("second") })
            frames.tick()
            #expect(recorder.log == [])

            frames.tick()
            #expect(recorder.log == ["second"])
        }
    }

    @Test func visibleRequestsRunInArrivalOrderAndARepeatKeepsItsPlace() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let first = NSObject()
        let second = NSObject()

        withExtendedLifetime((first, second)) {
            scheduler.request(node: first, isVisible: true, taker: RecordingTaker { recorder.log.append("first") })
            scheduler.request(node: second, isVisible: true, taker: RecordingTaker { recorder.log.append("second") })
            scheduler.request(
                node: first,
                isVisible: true,
                taker: RecordingTaker { recorder.log.append("first again") }
            )
            frames.tickPastWait()

            #expect(recorder.log == ["first again", "second"])
        }
    }

    @Test func aFrameStopsStartingBasesOnceFourMillisecondsIsSpent() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let first = NSObject()
        let second = NSObject()
        let third = NSObject()

        withExtendedLifetime((first, second, third)) {
            scheduler.request(node: first, isVisible: true, taker: costly("a", .milliseconds(3), recorder, clock))
            scheduler.request(node: second, isVisible: true, taker: costly("b", .milliseconds(3), recorder, clock))
            scheduler.request(node: third, isVisible: true, taker: costly("c", .milliseconds(3), recorder, clock))
            frames.tickPastWait()
            #expect(recorder.log == ["a", "b"])

            frames.tick()
            #expect(recorder.log == ["a", "b", "c"])
        }
    }

    @Test func aFrameAlwaysStartsAtLeastOneBaseEvenWhenItOverRunsTheBudget() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let first = NSObject()
        let second = NSObject()

        withExtendedLifetime((first, second)) {
            scheduler.request(node: first, isVisible: true, taker: costly("a", .milliseconds(11), recorder, clock))
            scheduler.request(node: second, isVisible: true, taker: costly("b", .milliseconds(3), recorder, clock))
            frames.tickPastWait()

            #expect(recorder.log == ["a"])
        }
    }

    @Test func cancelRemovesARequest() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let cancelled = NSObject()
        let kept = NSObject()

        withExtendedLifetime((cancelled, kept)) {
            scheduler.request(
                node: cancelled,
                isVisible: true,
                taker: RecordingTaker { recorder.log.append("cancelled") }
            )
            scheduler.request(node: kept, isVisible: true, taker: RecordingTaker { recorder.log.append("kept") })
            scheduler.cancel(node: cancelled)
            frames.tickPastWait()

            #expect(recorder.log == ["kept"])
        }
    }

    @Test func aHiddenNodesRequestIsHeldUntilItBecomesVisible() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let hidden = NSObject()
        let shown = NSObject()

        withExtendedLifetime((hidden, shown)) {
            scheduler.request(node: hidden, isVisible: false, taker: RecordingTaker { recorder.log.append("hidden") })
            scheduler.request(node: shown, isVisible: true, taker: RecordingTaker { recorder.log.append("shown") })
            frames.tickPastWait()
            #expect(recorder.log == ["shown"])

            scheduler.setVisible(node: hidden, isVisible: true)
            frames.tick()
            #expect(recorder.log == ["shown", "hidden"])
        }
    }

    @Test func setVisibleNeverQueuesARequest() {
        let frames = FakeFrameSource()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: ManualClock())
        let node = NSObject()

        scheduler.setVisible(node: node, isVisible: true)

        #expect(frames.isRunning == false)
    }

    @Test func theFrameSourceStopsOnceTheQueueDrains() {
        let frames = FakeFrameSource()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: ManualClock())
        let node = NSObject()

        withExtendedLifetime(node) {
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker {})
            #expect(frames.isRunning)

            frames.tickPastWait()
            #expect(frames.isRunning == false)
        }
    }

    @Test func theFrameSourceStopsWhenTheOnlyVisibleRequestIsCancelledOrHidden() {
        let frames = FakeFrameSource()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: ManualClock())
        let cancelled = NSObject()
        let hidden = NSObject()

        withExtendedLifetime((cancelled, hidden)) {
            scheduler.request(node: cancelled, isVisible: true, taker: RecordingTaker {})
            scheduler.cancel(node: cancelled)
            #expect(frames.isRunning == false)

            scheduler.request(node: hidden, isVisible: true, taker: RecordingTaker {})
            scheduler.setVisible(node: hidden, isVisible: false)
            #expect(frames.isRunning == false)
        }
    }

    @Test func theFrameSourceDoesNotRunWhileOnlyHiddenRequestsWait() {
        let frames = FakeFrameSource()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: ManualClock())
        let node = NSObject()

        withExtendedLifetime(node) {
            scheduler.request(node: node, isVisible: false, taker: RecordingTaker {})

            #expect(frames.isRunning == false)
        }
    }

    @Test func aHeldSchedulerTakesNoBaseUntilTheHoldIsReleased() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let node = NSObject()

        withExtendedLifetime(node) {
            var hold: MaterialsBaseHold? = scheduler.hold()
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("a") })
            frames.tick()

            #expect(recorder.log == [])
            #expect(frames.isRunning == false)

            hold = nil
            #expect(frames.isRunning)
            frames.tickPastWait()
            #expect(recorder.log == ["a"])
        }
    }

    @Test func aSchedulerStaysHeldUntilItsLastHoldIsReleased() {
        let recorder = Recorder()
        let frames = FakeFrameSource()
        let clock = ManualClock()
        let scheduler = MaterialsBaseScheduler(frameSource: frames, clock: clock)
        let node = NSObject()

        withExtendedLifetime(node) {
            var firstHold: MaterialsBaseHold? = scheduler.hold()
            var secondHold: MaterialsBaseHold? = scheduler.hold()
            scheduler.request(node: node, isVisible: true, taker: RecordingTaker { recorder.log.append("a") })

            firstHold = nil
            #expect(frames.isRunning == false)
            frames.tick()
            #expect(recorder.log == [])

            secondHold = nil
            #expect(frames.isRunning)
            frames.tickPastWait()
            #expect(recorder.log == ["a"])
        }
    }
}

@MainActor
private struct RecordingTaker: MaterialsBaseTaker {
    let work: @MainActor () -> Void

    func takeBase() {
        work()
    }
}

/// A take that records its name and spends `cost` of the frame's time.
@MainActor
private func costly(_ name: String, _ cost: Duration, _ recorder: Recorder, _ clock: ManualClock) -> RecordingTaker {
    RecordingTaker {
        recorder.log.append(name)
        clock.elapsed += cost
    }
}
