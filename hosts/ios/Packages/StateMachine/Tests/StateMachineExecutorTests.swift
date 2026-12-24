import Foundation
import os
import Testing
@testable import StateMachine

/// What gets saved under cancellation decides whether a stop is resumable or a permanent verdict.
struct StateMachineExecutorTests {
    @Test("every transition's memo is persisted until the terminal state")
    func persistsEachTransition() async throws {
        let store = RecordingStore()
        let machine = StateMachine(
            initialState: AnyStateMachineState(Step(remaining: 2)),
            factory: (),
            store: AnyStateMachineStoring(store)
        )

        let terminal = try await machine.executeUntilTerminal()

        #expect(terminal.isTerminal)
        #expect(store.saved == [1, 0])
    }

    @Test("a cancelled run saves no memo and throws instead of persisting the state's verdict")
    func cancellationSavesNothing() async throws {
        let store = RecordingStore()
        let machine = StateMachine(
            initialState: AnyStateMachineState(Step(remaining: 1, waitsForCancellation: true)),
            factory: (),
            store: AnyStateMachineStoring(store)
        )

        let run = Task { try await machine.executeUntilTerminal() }
        run.cancel()

        await #expect(throws: CancellationError.self) { try await run.value }
        #expect(store.saved.isEmpty)
    }
}

/// Answers cancellation with a terminal state, the way a payment state answers any error with a verdict.
private struct Step: StateMachineState {
    typealias StateFactory = Void
    typealias PersistentValue = Int

    let remaining: Int
    var waitsForCancellation = false

    var isTerminal: Bool { remaining == 0 }

    func transit(with _: Void) async -> AnyStateMachineState<Void, Int> {
        if waitsForCancellation {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(5))
            }
            return AnyStateMachineState(Step(remaining: 0))
        }
        return AnyStateMachineState(Step(remaining: remaining - 1))
    }

    func memo() async -> Int { remaining }
}

private final class RecordingStore: StateMachineStoring, @unchecked Sendable {
    private let memos = OSAllocatedUnfairLock(initialState: [Int]())

    var saved: [Int] { memos.withLock { $0 } }

    func loadStateMemo() async throws -> Int { saved.last ?? 0 }

    func saveStateMemo(_ value: Int) async throws {
        memos.withLock { $0.append(value) }
    }
}
